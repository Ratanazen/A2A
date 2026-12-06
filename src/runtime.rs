//! Central Neo A2A Desktop runtime owning DB, Tokio runtime, Orchestrator, and SystemMetrics.

use crate::agent_runner::AgentSessionManager;
use crate::auth::AuthProfileManager;
use crate::cli_adapter::{CliAdapter, CliInfo, ModelInfo};
use crate::db::Database;
use crate::events::{AppEvent, EventBus};
use crate::game_state::GameProgressionEngine;
use crate::git_workspace::GitWorkspaceManager;
use crate::models::{
    AiProvider, AuthMode, AuthProfile, is_pro_only_agy_model, resolve_agy_model_for_available,
    sync_effort_for_model,
};
use crate::orchestrator::A2AOrchestrator;
use crate::system_metrics::SystemMetricsCollector;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn default_fallback_models() -> Vec<ModelInfo> {
    vec![
        ModelInfo {
            model_id: "gemini-4-hydrogen-medium".into(),
            display_name: "Gemini 4 Hydrogen (Medium • Non-Pro Gmail Default)".into(),
        },
        ModelInfo {
            model_id: "gemini-4-hydrogen-low".into(),
            display_name: "Gemini 4 Hydrogen (Low • Fast / Quota Saver)".into(),
        },
        ModelInfo {
            model_id: "gemini-4-hydrogen-high".into(),
            display_name: "Gemini 4 Hydrogen (High • Non-Pro Gmail)".into(),
        },
        ModelInfo {
            model_id: "gemini-4-hydrogen-xhigh".into(),
            display_name: "Gemini 4 Hydrogen (XHigh • Non-Pro Gmail)".into(),
        },
    ]
}

#[derive(Clone)]
pub struct AppRuntime {
    pub data_dir: PathBuf,
    pub db: Database,
    pub bus: EventBus,
    pub auth: AuthProfileManager,
    pub git: GitWorkspaceManager,
    pub sessions: AgentSessionManager,
    pub orchestrator: A2AOrchestrator,
    pub progression: GameProgressionEngine,
    pub metrics: Arc<Mutex<SystemMetricsCollector>>,
    pub cli_info: Arc<Mutex<CliInfo>>,
    pub models: Arc<Mutex<Vec<ModelInfo>>>,
    pub account_models: Arc<Mutex<HashMap<String, Vec<ModelInfo>>>>,
    pub tokio_rt: Arc<tokio::runtime::Runtime>,
    quota_watcher_started: Arc<AtomicBool>,
}

impl AppRuntime {
    pub fn initialize(data_dir: Option<&Path>, project_path: Option<&Path>) -> Result<Self> {
        let base = data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                dirs::data_local_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("neo-a2a-desktop")
            });
        std::fs::create_dir_all(&base)?;

        let db = Database::open(base.join("neo_a2a.sqlite3"))?;
        if let Some(proj) = project_path {
            let p = proj.canonicalize().unwrap_or_else(|_| proj.to_path_buf());
            let _ = db.set_active_project(&p.to_string_lossy());
        }

        let bus = EventBus::new(5000);
        let auth = AuthProfileManager::new(db.clone(), bus.clone());
        let wt_root = db.get_setting_or(
            "worktree_root",
            &base.join("worktrees").to_string_lossy(),
        );
        let git = GitWorkspaceManager::new(db.clone(), wt_root)?;
        let sessions = AgentSessionManager::new(db.clone(), bus.clone(), auth.clone(), git.clone());
        let orchestrator = A2AOrchestrator::new(db.clone(), bus.clone(), git.clone(), sessions.clone());
        let progression = GameProgressionEngine::new(db.clone());
        let _ = progression.reconcile_from_backend();
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("neo-a2a-tokio")
                .build()?,
        );

        let initial_cli = CliAdapter::new(db.get_setting_or("cli_binary", "agy"));
        let cli_info = CliInfo {
            binary_path: initial_cli
                .resolve_binary()
                .unwrap_or_else(|| initial_cli.binary.clone()),
            installed: initial_cli.resolve_binary().is_some(),
            ..Default::default()
        };

        let mut initial_account_models = HashMap::new();
        for p in db.list_auth_profiles() {
            if p.auth_mode == AuthMode::CodexHome {
                let dir = if p.gcloud_config_dir.trim().is_empty() {
                    None
                } else {
                    Some(p.gcloud_config_dir.trim())
                };
                let list = CliAdapter::read_codex_models_from_dir(dir);
                if !list.is_empty() {
                    initial_account_models.insert(p.profile_id, list);
                }
            }
        }

        Ok(Self {
            data_dir: base,
            db,
            bus,
            auth,
            git,
            sessions,
            orchestrator,
            progression,
            metrics: Arc::new(Mutex::new(SystemMetricsCollector::new())),
            cli_info: Arc::new(Mutex::new(cli_info)),
            models: Arc::new(Mutex::new(default_fallback_models())),
            account_models: Arc::new(Mutex::new(initial_account_models)),
            tokio_rt,
            quota_watcher_started: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Return ONLY the models valid for a specific agent's `provider` and bound `auth_profile_id`
    /// ("follow model in account — never mix all providers together").
    pub fn models_for_agent_selection(
        &self,
        provider: AiProvider,
        auth_profile_id: &str,
        current_model: &str,
    ) -> Vec<ModelInfo> {
        let acct = self.db.get_auth_profile(auth_profile_id);
        let cached = self
            .account_models
            .lock()
            .unwrap()
            .get(auth_profile_id)
            .cloned()
            .unwrap_or_default();

        let mut list: Vec<ModelInfo> = match provider {
            AiProvider::Agy => {
                if !cached.is_empty() {
                    cached
                } else if let Some(ref ap) = acct {
                    match ap.auth_mode {
                        AuthMode::Adc if !ap.verification_status.is_online() => {
                            vec![ModelInfo {
                                model_id: String::new(),
                                display_name: "(Account unverified — CLI default)".into(),
                            }]
                        }
                        AuthMode::OsKeyring => {
                            let m = self.models.lock().unwrap().clone();
                            if m.is_empty() {
                                default_fallback_models()
                            } else {
                                m
                            }
                        }
                        _ => vec![ModelInfo {
                            model_id: String::new(),
                            display_name: "(Account mode mismatch — CLI default)".into(),
                        }],
                    }
                } else {
                    default_fallback_models()
                }
            }
            AiProvider::Codex => {
                let mut codex_models = if !cached.is_empty()
                    && acct.as_ref().is_some_and(|a| a.auth_mode == AuthMode::CodexHome)
                {
                    cached
                } else if let Some(ref ap) = acct
                    && ap.auth_mode == AuthMode::CodexHome
                {
                    let dir = if ap.gcloud_config_dir.trim().is_empty() {
                        None
                    } else {
                        Some(ap.gcloud_config_dir.trim())
                    };
                    CliAdapter::read_codex_models_from_dir(dir)
                } else {
                    Vec::new()
                };
                let mut out = vec![ModelInfo {
                    model_id: String::new(),
                    display_name: "(Codex default — config.toml)".into(),
                }];
                out.append(&mut codex_models);
                out
            }
            AiProvider::OpenCode => {
                let mut out = vec![ModelInfo {
                    model_id: String::new(),
                    display_name: if cached.is_empty() {
                        "(OpenCode default — verify slot to load models)".into()
                    } else {
                        "(OpenCode default)".into()
                    },
                }];
                if acct
                    .as_ref()
                    .is_some_and(|a| a.auth_mode == AuthMode::OpenCodeHome)
                {
                    out.extend(cached);
                }
                out
            }
            AiProvider::Gemini => vec![
                ModelInfo {
                    model_id: "gemini-3.8-flash".into(),
                    display_name: "Gemini 3.8 Flash".into(),
                },
                ModelInfo {
                    model_id: "gemini-3.6-flash".into(),
                    display_name: "Gemini 3.6 Flash".into(),
                },
                ModelInfo {
                    model_id: "gemini-3.5-flash-lite".into(),
                    display_name: "Gemini 3.5 Flash-Lite".into(),
                },
                ModelInfo {
                    model_id: String::new(),
                    display_name: "(Gemini CLI default)".into(),
                },
            ],
            AiProvider::Claude | AiProvider::Custom => vec![ModelInfo {
                model_id: String::new(),
                display_name: "(CLI default)".into(),
            }],
        };

        let cur = current_model.trim();
        if !cur.is_empty() && !list.iter().any(|m| m.model_id == cur) {
            let note = if provider == AiProvider::Agy && is_pro_only_agy_model(cur) {
                format!("{cur} (Pro only)")
            } else {
                format!("{cur} (saved)")
            };
            list.insert(
                0,
                ModelInfo {
                    model_id: cur.to_string(),
                    display_name: note,
                },
            );
        }
        list
    }

    pub async fn refresh_account_models(&self, profile_id: &str) -> Vec<ModelInfo> {
        let Some(profile) = self.db.get_auth_profile(profile_id) else {
            return Vec::new();
        };
        let discovered = self.auth.discover_models_for_profile(&profile).await;
        {
            let mut map = self.account_models.lock().unwrap();
            if discovered.is_empty() {
                map.remove(profile_id);
            } else {
                map.insert(profile_id.to_string(), discovered.clone());
            }
        }
        self.reconcile_agy_agents_for_account(profile_id, &discovered);
        self.bus.publish(AppEvent::ModelsUpdated);
        discovered
    }

    pub async fn refresh_models_for_profiles(&self, profiles: Vec<AuthProfile>) {
        let mut join_set = tokio::task::JoinSet::new();
        for prof in profiles {
            let auth_m = self.auth.clone();
            join_set.spawn(async move {
                let ms = auth_m.discover_models_for_profile(&prof).await;
                (prof.profile_id, ms)
            });
        }
        while let Some(res) = join_set.join_next().await {
            if let Ok((pid, models)) = res {
                {
                    let mut map = self.account_models.lock().unwrap();
                    if models.is_empty() {
                        map.remove(&pid);
                    } else {
                        map.insert(pid.clone(), models.clone());
                    }
                }
                self.reconcile_agy_agents_for_account(&pid, &models);
            }
        }
        self.bus.publish(AppEvent::ModelsUpdated);
    }

    pub async fn verify_profile_and_models(&self, profile_id: &str) -> Result<AuthProfile> {
        let prof = self.auth.verify_profile(profile_id, None).await?;
        if prof.verification_status.is_online() {
            self.sessions.clear_auth_errors_for_profile(&prof.profile_id);
        }
        let _ = self.refresh_account_models(profile_id).await;
        Ok(prof)
    }

    pub async fn verify_all_and_models(&self) -> Vec<AuthProfile> {
        let all = self.auth.verify_all_profiles().await;
        for prof in &all {
            if prof.verification_status.is_online() {
                self.sessions.clear_auth_errors_for_profile(&prof.profile_id);
            }
        }
        self.refresh_models_for_profiles(all.clone()).await;
        all
    }

    pub fn spawn_refresh_account_models(&self, profile_id: &str) {
        let rt = self.clone();
        let pid = profile_id.to_string();
        self.tokio_rt.spawn(async move {
            let _ = rt.refresh_account_models(&pid).await;
        });
    }

    fn reconcile_agy_agents_for_account(&self, profile_id: &str, live_models: &[ModelInfo]) {
        if live_models.is_empty() {
            return;
        }
        let live_ids: Vec<String> = live_models.iter().map(|m| m.model_id.clone()).collect();
        for mut ag in self.db.list_agent_profiles() {
            if ag.provider == AiProvider::Agy && ag.auth_profile_id == profile_id {
                let (resolved, reason) = resolve_agy_model_for_available(&ag.model, &live_ids);
                let synced_eff = sync_effort_for_model(&resolved, ag.effort);
                if resolved != ag.model || synced_eff != ag.effort {
                    let old = ag.model.clone();
                    ag.model = resolved.clone();
                    ag.effort = synced_eff;
                    if self.db.upsert_agent_profile(&ag).is_ok() {
                        self.bus
                            .publish(AppEvent::AgentStateChanged(ag.agent_id.clone()));
                        if let Some(why) = reason {
                            self.bus.emit_log(crate::models::LogEntry {
                                timestamp: crate::models::now_ts(),
                                agent_id: ag.agent_id,
                                level: "INFO".into(),
                                message: format!(
                                    "{why}: updated model '{}' -> '{}' (effort={}).",
                                    old,
                                    resolved,
                                    synced_eff.as_str()
                                ),
                                task_id: None,
                            });
                        }
                    }
                }
            }
        }
    }

    pub fn spawn_environment_discovery(&self) {
        let rt = self.clone();
        self.tokio_rt.spawn(async move {
            let bin = rt.db.get_setting_or("cli_binary", "agy");
            let adapter = CliAdapter::new(bin);
            let info = adapter.inspect_environment().await;
            let installed = info.installed;
            *rt.cli_info.lock().unwrap() = info;
            let _ = rt.auth.detect_backend_versions();
            rt.auth.ensure_host_cli_slots_seeded();
            rt.bus.publish(AppEvent::CliInfoUpdated);
            if installed {
                let live_models = adapter.list_models().await;
                if !live_models.is_empty() {
                    *rt.models.lock().unwrap() = live_models;
                }
            }
            // Automatically verify all configured account profiles and discover per-account models
            let profiles = rt.auth.verify_all_profiles().await;
            for p in &profiles {
                if p.verification_status.is_online() {
                    rt.sessions.clear_auth_errors_for_profile(&p.profile_id);
                }
            }
            let _ = rt.sessions.evaluate_quota_reserve_and_recovery().await;
            rt.refresh_models_for_profiles(profiles).await;

            // Spawn singleton background recovery watcher for guarded accounts
            if !rt.quota_watcher_started.swap(true, Ordering::SeqCst) {
                let rt_w = rt.clone();
                rt.tokio_rt.spawn(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(45)).await;
                        let guarded = rt_w.db.get_guarded_profiles();
                        if guarded.is_empty() {
                            continue;
                        }
                        for pid in guarded {
                            let _ = rt_w.auth.verify_profile(&pid, None).await;
                        }
                        let _ = rt_w.sessions.evaluate_quota_reserve_and_recovery().await;
                    }
                });
            }
        });
    }

    pub fn shutdown(&self) {
        let sessions = self.sessions.clone();
        self.tokio_rt.block_on(async move {
            sessions.stop_all().await;
        });
    }
}
