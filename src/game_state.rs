//! Persistent game progression (XP, levels, achievements, milestones, success rate)
//! strictly derived from real SQLite backend state and verified A2A execution.

use crate::db::Database;
use crate::models::{
    AgentRole, ApprovalStatus, TaskStatus, WorkInviteStatus, WorkflowStage,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelInfo {
    pub level: u32,
    pub rank_title: String,
    pub total_xp: u64,
    pub level_floor_xp: u64,
    pub next_level_xp: u64,
    pub progress_fraction: f64,
}

pub fn compute_level_info(total_xp: u64) -> LevelInfo {
    let thresholds: &[(u64, &str)] = &[
        (0, "Startup Lab"),
        (100, "Agile Studio"),
        (250, "A2A Forge"),
        (500, "Neural Workshop"),
        (850, "Autonomous HQ"),
        (1300, "Quantum Command"),
        (1900, "Apex Orchestrator"),
        (2600, "Singularity Core"),
    ];

    let mut level = 1u32;
    let mut rank_title = thresholds[0].1.to_string();
    let mut floor = 0u64;
    let mut next = 100u64;

    for i in 0..thresholds.len() {
        if total_xp >= thresholds[i].0 {
            level = (i + 1) as u32;
            rank_title = thresholds[i].1.to_string();
            floor = thresholds[i].0;
            next = if i + 1 < thresholds.len() {
                thresholds[i + 1].0
            } else {
                floor + 800
            };
        }
    }

    if total_xp >= thresholds.last().unwrap().0 + 800 {
        let extra = total_xp - thresholds.last().unwrap().0;
        let step_idx = extra / 800;
        level = thresholds.len() as u32 + step_idx as u32;
        floor = thresholds.last().unwrap().0 + step_idx * 800;
        next = floor + 800;
        rank_title = format!("Apex Orchestrator Tier {}", step_idx + 1);
    }

    let span = (next.saturating_sub(floor)).max(1) as f64;
    let progress_fraction = (total_xp.saturating_sub(floor) as f64 / span).clamp(0.0, 1.0);

    LevelInfo {
        level,
        rank_title,
        total_xp,
        level_floor_xp: floor,
        next_level_xp: next,
        progress_fraction,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchievementState {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub xp_bonus: u64,
    pub unlocked_at: Option<f64>,
    pub badge_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMilestone {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub completed: bool,
    pub progress_label: String,
}

#[derive(Debug, Clone, Default)]
pub struct ReconcileDelta {
    pub xp_gained: u64,
    pub coins_gained: u64,
    pub leveled_up_to: Option<u32>,
    pub newly_unlocked: Vec<AchievementState>,
    pub newly_completed_tasks: Vec<(String, String, u64)>,
    pub newly_completed_workflows: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeUpgradeState {
    pub id: String,
    pub title: String,
    pub description: String,
    pub cost_coins: u64,
    pub unlocked_at: Option<f64>,
    pub badge_tag: String,
}

pub fn upgrade_catalog() -> Vec<OfficeUpgradeState> {
    vec![
        OfficeUpgradeState {
            id: "holo_meeting_core".into(),
            title: "Holo Meeting Core".into(),
            description: "Upgrades the Meeting Room table with a rotating neon holographic A2A core.".into(),
            cost_coins: 30,
            unlocked_at: None,
            badge_tag: "◈".into(),
        },
        OfficeUpgradeState {
            id: "cyber_arcade".into(),
            title: "Cyber Arcade Cabinet".into(),
            description: "Adds a pixel-art neon arcade cabinet in the Relaxation Lounge.".into(),
            cost_coins: 50,
            unlocked_at: None,
            badge_tag: "🕹".into(),
        },
        OfficeUpgradeState {
            id: "trophy_pedestal".into(),
            title: "Golden Trophy Pedestal".into(),
            description: "Places a glowing Golden Trophy showcase inside the Manager Office.".into(),
            cost_coins: 75,
            unlocked_at: None,
            badge_tag: "🏆".into(),
        },
        OfficeUpgradeState {
            id: "quantum_cooling".into(),
            title: "Quantum Server Cooling".into(),
            description: "Adds neon cyan/purple cryo rings to the Server Room racks.".into(),
            cost_coins: 90,
            unlocked_at: None,
            badge_tag: "❄".into(),
        },
    ]
}

pub fn achievement_catalog() -> Vec<AchievementState> {
    vec![
        AchievementState {
            id: "first_spark".into(),
            title: "First Spark".into(),
            description: "Complete your first real AI task.".into(),
            category: "Execution".into(),
            xp_bonus: 25,
            unlocked_at: None,
            badge_tag: "⚡".into(),
        },
        AchievementState {
            id: "squad_online".into(),
            title: "Full Squad Online".into(),
            description: "Have 4 agent accounts verified or 4 agents active simultaneously.".into(),
            category: "Team".into(),
            xp_bonus: 40,
            unlocked_at: None,
            badge_tag: "★".into(),
        },
        AchievementState {
            id: "a2a_bridge".into(),
            title: "A2A Neural Bridge".into(),
            description: "Exchange an Agent-to-Agent message packet across the studio.".into(),
            category: "Collaboration".into(),
            xp_bonus: 25,
            unlocked_at: None,
            badge_tag: "⇄".into(),
        },
        AchievementState {
            id: "human_gatekeeper".into(),
            title: "Human Gatekeeper".into(),
            description: "Review and approve a human decision gate.".into(),
            category: "Governance".into(),
            xp_bonus: 30,
            unlocked_at: None,
            badge_tag: "✓".into(),
        },
        AchievementState {
            id: "qa_pass".into(),
            title: "Zero-Defect QA".into(),
            description: "Receive a VERDICT: PASS from Tester / QA.".into(),
            category: "Quality".into(),
            xp_bonus: 40,
            unlocked_at: None,
            badge_tag: "⚗".into(),
        },
        AchievementState {
            id: "code_approved".into(),
            title: "Code Guardian".into(),
            description: "Receive a VERDICT: APPROVED from Reviewer.".into(),
            category: "Quality".into(),
            xp_bonus: 40,
            unlocked_at: None,
            badge_tag: "🛡".into(),
        },
        AchievementState {
            id: "pipeline_master".into(),
            title: "8-Stage Conductor".into(),
            description: "Complete a full 8-stage A2A workflow pipeline.".into(),
            category: "Mastery".into(),
            xp_bonus: 80,
            unlocked_at: None,
            badge_tag: "∞".into(),
        },
        AchievementState {
            id: "token_10k".into(),
            title: "10K Token Forge".into(),
            description: "Process 10,000+ real tokens across team agents.".into(),
            category: "Scale".into(),
            xp_bonus: 35,
            unlocked_at: None,
            badge_tag: "◈".into(),
        },
        AchievementState {
            id: "veteran_five".into(),
            title: "Sprint Veteran".into(),
            description: "Complete 5 real tasks cleanly.".into(),
            category: "Execution".into(),
            xp_bonus: 60,
            unlocked_at: None,
            badge_tag: "🏆".into(),
        },
        AchievementState {
            id: "polyglot_ops".into(),
            title: "Multi-Provider Ops".into(),
            description: "Configure 2+ distinct AI providers or verified account slots.".into(),
            category: "Architecture".into(),
            xp_bonus: 50,
            unlocked_at: None,
            badge_tag: "❖".into(),
        },
    ]
}

#[derive(Clone)]
pub struct GameProgressionEngine {
    db: Database,
}

impl GameProgressionEngine {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn level_info(&self) -> LevelInfo {
        compute_level_info(self.db.total_xp())
    }

    pub fn agent_level(&self, agent_id: &str) -> LevelInfo {
        let map = self.db.agent_xp_map();
        let xp = map.get(agent_id).copied().unwrap_or(0);
        compute_level_info(xp)
    }

    pub fn available_coins(&self) -> u64 {
        self.db.available_coins()
    }

    pub fn total_coins_earned(&self) -> u64 {
        self.db.total_coins_earned()
    }

    pub fn list_upgrades(&self) -> Vec<OfficeUpgradeState> {
        let unlocked = self.db.list_unlocked_upgrades();
        upgrade_catalog()
            .into_iter()
            .map(|mut u| {
                u.unlocked_at = unlocked.get(&u.id).copied();
                u
            })
            .collect()
    }

    pub fn purchase_upgrade(&self, upgrade_id: &str) -> anyhow::Result<bool> {
        let Some(u) = upgrade_catalog().into_iter().find(|u| u.id == upgrade_id) else {
            anyhow::bail!("Unknown office upgrade '{upgrade_id}'.");
        };
        let bought = self.db.purchase_office_upgrade(&u.id, u.cost_coins)?;
        if bought {
            self.db.record_audit(
                "game_upgrade",
                "user",
                &format!("Unlocked studio upgrade '{}' for {} coins.", u.title, u.cost_coins),
            );
        }
        Ok(bought)
    }

    pub fn list_achievements(&self) -> Vec<AchievementState> {
        let unlocked = self.db.list_unlocked_achievements();
        achievement_catalog()
            .into_iter()
            .map(|mut a| {
                a.unlocked_at = unlocked.get(&a.id).copied();
                a
            })
            .collect()
    }

    /// Compute real task success rate (`completed / (completed + failed)`).
    pub fn compute_success_rate(&self) -> Option<f64> {
        let st = self.db.get_task_stats();
        let denom = st.completed + st.failed;
        if denom == 0 {
            None
        } else {
            Some((st.completed as f64 / denom as f64) * 100.0)
        }
    }

    /// Compute honest project milestones from real project state, tasks, invites, and workflows.
    pub fn compute_project_milestones(&self, project_path: &str) -> Vec<ProjectMilestone> {
        let path_exists = !project_path.trim().is_empty() && std::path::Path::new(project_path.trim()).is_dir();
        let agents = self.db.list_agent_profiles();
        let auths = self.db.list_auth_profiles();
        let online_accts = auths.iter().filter(|a| a.verification_status.is_online()).count();
        let enabled_agents = agents.iter().filter(|a| a.enabled).count();

        let proj_opt = self.db.get_project_by_path(project_path);
        let invites = self
            .db
            .list_work_invites(proj_opt.as_ref().map(|p| p.project_id.as_str()));
        let joined_invites = invites
            .iter()
            .filter(|i| i.status == WorkInviteStatus::Accepted)
            .count();

        let tasks = self.db.list_tasks(None, None, None);
        let project_tasks: Vec<_> = tasks
            .iter()
            .filter(|t| t.project_path.is_empty() || t.project_path == project_path)
            .collect();
        let workflows = self.db.list_workflows(20);
        let proj_wfs: Vec<_> = workflows
            .iter()
            .filter(|w| w.project_path == project_path)
            .collect();

        let arch_done = project_tasks
            .iter()
            .any(|t| t.target_role == AgentRole::Architect && t.status == TaskStatus::Completed)
            || proj_wfs.iter().any(|w| {
                !matches!(w.current_stage, WorkflowStage::Plan | WorkflowStage::Cancelled)
            });

        let dev_done = project_tasks
            .iter()
            .any(|t| t.target_role == AgentRole::Developer && t.status == TaskStatus::Completed)
            || proj_wfs.iter().any(|w| {
                matches!(
                    w.current_stage,
                    WorkflowStage::Test
                        | WorkflowStage::Review
                        | WorkflowStage::Fix
                        | WorkflowStage::Retest
                        | WorkflowStage::Report
                        | WorkflowStage::Completed
                )
            });

        let msgs = self.db.list_a2a_messages(None, None, 200);
        let qa_or_rev_done = msgs
            .iter()
            .any(|m| m.verdict == "PASS" || m.verdict == "APPROVED")
            || project_tasks.iter().any(|t| {
                matches!(t.target_role, AgentRole::Tester | AgentRole::Reviewer)
                    && t.status == TaskStatus::Completed
            });

        let gates = self.db.list_approval_gates(false);
        let shipped = proj_wfs
            .iter()
            .any(|w| w.current_stage == WorkflowStage::Completed || w.status == "completed")
            || gates
                .iter()
                .any(|g| g.gate_type == "apply_worktree" && g.status == ApprovalStatus::Approved);

        vec![
            ProjectMilestone {
                id: "ws_connected".into(),
                title: "1. Workspace Ready".into(),
                detail: if path_exists {
                    format!("Active workspace connected: {project_path}")
                } else {
                    "Select a valid local project directory.".into()
                },
                completed: path_exists,
                progress_label: if path_exists { "Ready".into() } else { "Missing".into() },
            },
            ProjectMilestone {
                id: "team_enrolled".into(),
                title: "2. Squad & Accounts".into(),
                detail: format!(
                    "{enabled_agents} agents enabled, {online_accts}/{} accounts online, {joined_invites} project invite(s) joined",
                    auths.len()
                ),
                completed: enabled_agents > 0 && (online_accts > 0 || joined_invites > 0),
                progress_label: format!("{online_accts} online"),
            },
            ProjectMilestone {
                id: "arch_planned".into(),
                title: "3. Architecture Planned".into(),
                detail: "Architect completed planning or workflow advanced past Plan.".into(),
                completed: arch_done,
                progress_label: if arch_done { "Done".into() } else { "Pending".into() },
            },
            ProjectMilestone {
                id: "dev_built".into(),
                title: "4. Feature Implemented".into(),
                detail: "Developer completed implementation task in isolated workspace.".into(),
                completed: dev_done,
                progress_label: if dev_done { "Done".into() } else { "Pending".into() },
            },
            ProjectMilestone {
                id: "qa_verified".into(),
                title: "5. QA & Code Review".into(),
                detail: "Tester / QA passed checks or Reviewer approved changes.".into(),
                completed: qa_or_rev_done,
                progress_label: if qa_or_rev_done { "Verified".into() } else { "Pending".into() },
            },
            ProjectMilestone {
                id: "deploy_approved".into(),
                title: "6. Approved & Shipped".into(),
                detail: "Full 8-stage pipeline completed or worktree patch approved.".into(),
                completed: shipped,
                progress_label: if shipped { "Shipped ✓".into() } else { "In Progress".into() },
            },
        ]
    }

    /// Idempotently reconcile XP and achievements against real persisted backend records.
    pub fn reconcile_from_backend(&self) -> ReconcileDelta {
        let before_level = self.level_info().level;
        let mut delta = ReconcileDelta::default();

        // 1. Completed tasks
        let tasks = self.db.list_tasks(Some(TaskStatus::Completed), None, None);
        let mut completed_count = 0usize;
        for t in &tasks {
            completed_count += 1;
            let (xp, coins) = if t.workflow_id.is_some() { (50, 25) } else { (35, 15) };
            let key = format!("task:{}", t.task_id);
            let owner = if t.owner_agent_id.is_empty() {
                t.target_role.as_str()
            } else {
                t.owner_agent_id.as_str()
            };
            if self
                .db
                .award_reward_once(&key, owner, xp, coins, &format!("Completed task: {}", t.title))
                .unwrap_or(false)
            {
                delta.xp_gained += xp;
                delta.coins_gained += coins;
                delta
                    .newly_completed_tasks
                    .push((t.task_id.clone(), owner.to_string(), xp));
            }
        }

        // 2. Completed 8-stage workflows
        let workflows = self.db.list_workflows(100);
        let mut completed_wf_count = 0usize;
        for wf in &workflows {
            if wf.current_stage == WorkflowStage::Completed || wf.status == "completed" {
                completed_wf_count += 1;
                let key = format!("wf:{}", wf.workflow_id);
                if self
                    .db
                    .award_reward_once(
                        &key,
                        "architect",
                        100,
                        60,
                        &format!("Completed 8-stage workflow: {}", wf.title),
                    )
                    .unwrap_or(false)
                {
                    delta.xp_gained += 100;
                    delta.coins_gained += 60;
                    delta.newly_completed_workflows.push(wf.workflow_id.clone());
                }
            }
        }

        // 3. Approved gates
        let gates = self.db.list_approval_gates(false);
        let mut approved_gates = 0usize;
        for g in &gates {
            if g.status == ApprovalStatus::Approved {
                approved_gates += 1;
                let key = format!("gate:{}", g.gate_id);
                if self
                    .db
                    .award_reward_once(&key, "architect", 20, 10, &format!("Approved gate: {}", g.title))
                    .unwrap_or(false)
                {
                    delta.xp_gained += 20;
                    delta.coins_gained += 10;
                }
            }
        }

        // 4. A2A messages
        let msgs = self.db.list_a2a_messages(None, None, 200);
        for m in &msgs {
            let key = format!("msg:{}", m.message_id);
            let sender = if m.sender_agent_id.is_empty() {
                "architect"
            } else {
                m.sender_agent_id.as_str()
            };
            if self
                .db
                .award_reward_once(&key, sender, 5, 3, &format!("A2A exchange: {}", m.summary))
                .unwrap_or(false)
            {
                delta.xp_gained += 5;
                delta.coins_gained += 3;
            }
        }

        // 5. Work invites accepted
        let invites = self.db.list_work_invites(None);
        for inv in &invites {
            if inv.status == WorkInviteStatus::Accepted {
                let key = format!("inv:{}", inv.invite_id);
                if self
                    .db
                    .award_reward_once(
                        &key,
                        &inv.agent_id,
                        15,
                        10,
                        &format!("Joined project workspace: {}", inv.project_path),
                    )
                    .unwrap_or(false)
                {
                    delta.xp_gained += 15;
                    delta.coins_gained += 10;
                }
            }
        }

        // 6. Check Achievements
        let auths = self.db.list_auth_profiles();
        let agents = self.db.list_agent_profiles();
        let online_accts = auths.iter().filter(|a| a.verification_status.is_online()).count();
        let (_, _, _, total_tokens) = self.db.get_team_token_totals();
        let distinct_providers: HashSet<_> = agents.iter().map(|a| a.provider).collect();

        let qa_pass = msgs.iter().any(|m| m.verdict == "PASS");
        let code_approved = msgs.iter().any(|m| m.verdict == "APPROVED");

        let checks = [
            ("first_spark", completed_count >= 1),
            ("squad_online", online_accts >= 4),
            ("a2a_bridge", !msgs.is_empty()),
            ("human_gatekeeper", approved_gates >= 1),
            ("qa_pass", qa_pass),
            ("code_approved", code_approved),
            ("pipeline_master", completed_wf_count >= 1),
            ("token_10k", total_tokens >= 10_000),
            ("veteran_five", completed_count >= 5),
            ("polyglot_ops", distinct_providers.len() >= 2 || online_accts >= 2),
        ];

        let catalog: HashMap<String, AchievementState> = achievement_catalog()
            .into_iter()
            .map(|a| (a.id.clone(), a))
            .collect();

        for (id, earned) in checks {
            if earned && self.db.unlock_achievement(id).unwrap_or(false)
                && let Some(def) = catalog.get(id)
            {
                let key = format!("ach:{id}");
                let coins_bonus = (def.xp_bonus / 2).max(10);
                if self
                    .db
                    .award_reward_once(
                        &key,
                        "architect",
                        def.xp_bonus,
                        coins_bonus,
                        &format!("Unlocked achievement: {}", def.title),
                    )
                    .unwrap_or(false)
                {
                    delta.xp_gained += def.xp_bonus;
                    delta.coins_gained += coins_bonus;
                }
                let mut unlocked_def = def.clone();
                unlocked_def.unlocked_at = Some(crate::models::now_ts());
                delta.newly_unlocked.push(unlocked_def);
            }
        }

        let after_level = self.level_info().level;
        if after_level > before_level {
            delta.leveled_up_to = Some(after_level);
        }

        delta
    }
}
