//! 2D Isometric Office Simulation state, coordinate projection, pathfinding,
//! character activity state machine, A2A beam animations, particles, and hit-testing.

use crate::game_state::ReconcileDelta;
use crate::models::{
    A2AMessage, AgentProfile, AgentRole, AgentRuntimeState, AgentStatus, CliMode, TaskStats,
    WorkflowStage, now_ts,
};
use crate::runtime::AppRuntime;
use crate::system_metrics::SystemMetricsSnapshot;
use std::collections::{HashMap, HashSet, VecDeque};

pub const GRID_COLS: f64 = 18.0;
pub const GRID_ROWS: f64 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacingDir {
    SE,
    SW,
    NE,
    NW,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterActivity {
    AwayOffline,
    Walking,
    SittingIdle,
    Typing,
    ReadingDocs,
    Thinking,
    Communicating,
    CompletingTask,
    Celebrating,
    Lounging,
    ErrorAlert,
}

impl CharacterActivity {
    pub fn label(&self) -> &'static str {
        match self {
            Self::AwayOffline => "Offline",
            Self::Walking => "Walking",
            Self::SittingIdle => "Ready / Idle",
            Self::Typing => "Coding / Typing",
            Self::ReadingDocs => "Reading Docs",
            Self::Thinking => "Thinking...",
            Self::Communicating => "A2A Sync",
            Self::CompletingTask => "Task Done ✓",
            Self::Celebrating => "Deploying! 🎉",
            Self::Lounging => "On Break",
            Self::ErrorAlert => "Error Alert!",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractiveTarget {
    ManagerDesk,
    ApprovalArea,
    ProjectBoard,
    TaskKiosk,
    MeetingRoom,
    ServerRoom,
    RelaxationArea,
    StorageEquipment,
    AgentDesk(String),
    AgentCharacter(String),
}

impl InteractiveTarget {
    pub fn agent_id(&self) -> Option<&str> {
        match self {
            Self::AgentDesk(id) | Self::AgentCharacter(id) => Some(id.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HitBox {
    pub target: InteractiveTarget,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub depth: f64,
    pub tooltip: String,
}

pub type IsometricMap = IsoCamera;

#[derive(Debug, Clone, Copy)]
pub struct IsoCamera {
    pub origin_x: f64,
    pub origin_y: f64,
    pub tile_w: f64,
    pub tile_h: f64,
}

impl IsoCamera {
    pub fn fit_canvas(width: f64, height: f64, user_zoom: f64, pan_x: f64, pan_y: f64) -> Self {
        Self::fit_canvas_for_rows(width, height, user_zoom, pan_x, pan_y, GRID_ROWS)
    }

    pub fn fit_canvas_for_rows(
        width: f64,
        height: f64,
        user_zoom: f64,
        pan_x: f64,
        pan_y: f64,
        grid_rows: f64,
    ) -> Self {
        let w = width.max(320.0);
        let h = height.max(240.0);
        let rows = grid_rows.max(GRID_ROWS);
        let span_units = (GRID_COLS + rows) * 0.5;
        let base_tile_w = ((w * 0.92) / (span_units + 0.5))
            .min((h * 0.86) / (span_units * 0.66))
            .clamp(22.0, 96.0);
        let tile_w = base_tile_w * user_zoom.clamp(0.55, 2.2);
        let tile_h = tile_w * 0.5;
        let cy_grid = rows * 0.5;
        let origin_x = (w * 0.5) - (9.0 - cy_grid) * 0.5 * tile_w + pan_x;
        let origin_y = (h * 0.5) - ((9.0 + cy_grid) * 0.5 - 0.6) * tile_h + pan_y;
        Self {
            origin_x,
            origin_y,
            tile_w,
            tile_h,
        }
    }

    pub fn to_screen(&self, gx: f64, gy: f64, gz: f64) -> (f64, f64) {
        let sx = self.origin_x + (gx - gy) * (self.tile_w * 0.5);
        let sy = self.origin_y + (gx + gy) * (self.tile_h * 0.5) - gz * self.tile_h;
        (sx, sy)
    }

    pub fn to_grid(&self, sx: f64, sy: f64) -> (f64, f64) {
        let dx = (sx - self.origin_x) / (self.tile_w * 0.5);
        let dy = (sy - self.origin_y) / (self.tile_h * 0.5);
        let gx = (dx + dy) * 0.5;
        let gy = (dy - dx) * 0.5;
        (gx, gy)
    }
}

#[derive(Debug, Clone)]
pub struct CharacterAppearance {
    pub skin: (f64, f64, f64),
    pub hair: (f64, f64, f64),
    pub top: (f64, f64, f64),
    pub accent: (f64, f64, f64),
    pub pants: (f64, f64, f64),
    pub has_glasses: bool,
    pub has_headset: bool,
    pub has_tie: bool,
    pub hair_style: u8,
}

impl CharacterAppearance {
    pub fn manager() -> Self {
        Self {
            skin: (0.95, 0.80, 0.68),
            hair: (0.20, 0.24, 0.36),
            top: (0.11, 0.19, 0.38),
            accent: (0.16, 0.82, 0.98),
            pants: (0.08, 0.12, 0.22),
            has_glasses: true,
            has_headset: true,
            has_tie: true,
            hair_style: 0,
        }
    }

    pub fn for_role(role: AgentRole, pos_idx: usize) -> Self {
        let shift = ((pos_idx / 4) % 3) as f64 * 0.08;
        match role {
            AgentRole::Architect => Self {
                skin: if pos_idx >= 4 { (0.88, 0.72, 0.58) } else { (0.94, 0.78, 0.65) },
                hair: if pos_idx >= 4 { (0.14, 0.22, 0.36) } else { (0.28, 0.18, 0.13) },
                top: (0.15 + shift, 0.44, (0.86 - shift).max(0.45)),
                accent: if pos_idx >= 4 { (0.20, 0.92, 0.86) } else { (0.22, 0.86, 1.00) },
                pants: (0.12, 0.16, 0.28),
                has_glasses: true,
                has_headset: pos_idx >= 4,
                has_tie: true,
                hair_style: if pos_idx >= 4 { 2 } else { 1 },
            },
            AgentRole::Developer => Self {
                skin: if pos_idx >= 4 { (0.95, 0.80, 0.68) } else { (0.92, 0.76, 0.64) },
                hair: if pos_idx >= 4 { (0.34, 0.16, 0.26) } else { (0.10, 0.12, 0.19) },
                top: (0.09 + shift * 1.4, (0.54 - shift).max(0.28), 0.66 + shift * 0.5),
                accent: if pos_idx >= 4 { (0.92, 0.42, 0.86) } else { (0.18, 0.90, 0.76) },
                pants: (0.11, 0.14, 0.24),
                has_glasses: pos_idx >= 4 && pos_idx.is_multiple_of(2),
                has_headset: true,
                has_tie: false,
                hair_style: if pos_idx >= 4 { ((pos_idx % 4) + 1) as u8 } else { 2 },
            },
            AgentRole::Tester => Self {
                skin: if pos_idx >= 4 { (0.90, 0.72, 0.60) } else { (0.84, 0.64, 0.50) },
                hair: if pos_idx >= 4 { (0.18, 0.36, 0.42) } else { (0.12, 0.10, 0.20) },
                top: ((0.46 - shift).max(0.22), 0.24 + shift, 0.78),
                accent: if pos_idx >= 4 { (0.32, 0.94, 0.64) } else { (0.76, 0.48, 1.00) },
                pants: (0.14, 0.13, 0.26),
                has_glasses: true,
                has_headset: pos_idx >= 4,
                has_tie: false,
                hair_style: if pos_idx >= 4 { 1 } else { 3 },
            },
            AgentRole::Reviewer => {
                let extra = (pos_idx % 2) as f64 * 0.06;
                Self {
                    skin: if pos_idx >= 4 { (0.86, 0.68, 0.54) } else { (0.96, 0.82, 0.72) },
                    hair: if pos_idx >= 4 { (0.22, 0.28, 0.46) } else { (0.58, 0.42, 0.20) },
                    top: (0.24 + extra, 0.30 + shift, 0.62),
                    accent: if pos_idx >= 4 { (0.42, 0.72, 1.00) } else { (0.96, 0.72, 0.26) },
                    pants: (0.13, 0.15, 0.26),
                    has_glasses: true,
                    has_headset: pos_idx >= 4,
                    has_tie: true,
                    hair_style: if pos_idx >= 4 { 2 } else { 4 },
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeskSlot {
    pub agent_id: String,
    pub display_name: String,
    pub role: AgentRole,
    pub desk_gx: f64,
    pub desk_gy: f64,
    pub seat_gx: f64,
    pub seat_gy: f64,
    pub accent: (f64, f64, f64),
    pub is_overflow: bool,
}

pub fn workstation_coords(index: usize) -> (f64, f64, f64, f64, (f64, f64, f64), bool) {
    match index {
        // Core 4 IT Department island workstations
        0 => (7.8, 6.8, 6.75, 6.8, (0.22, 0.74, 1.00), false), // Agent 1: Architect
        1 => (10.9, 6.8, 9.85, 6.8, (0.18, 0.88, 0.78), false), // Agent 2: Developer
        2 => (7.8, 10.2, 6.75, 10.2, (0.68, 0.40, 1.00), false), // Agent 3: Tester / QA
        3 => (10.9, 10.2, 9.85, 10.2, (0.45, 0.56, 1.00), false), // Agent 4: Reviewer
        // Dynamic 2-column IT expansion bay for Agents 5..N (zero overlap)
        other => {
            let rel = other - 4;
            let row_pair = rel / 2;
            let col = rel % 2;
            let gy = 13.4 + (row_pair as f64) * 3.0;
            let (desk_gx, seat_gx) = if col == 0 { (7.8, 6.75) } else { (10.9, 9.85) };
            let palette = [
                (0.14, 0.86, 0.96),
                (0.92, 0.36, 0.82),
                (0.30, 0.92, 0.62),
                (1.00, 0.68, 0.24),
                (0.56, 0.50, 1.00),
                (1.00, 0.42, 0.56),
            ];
            (desk_gx, gy, seat_gx, gy, palette[rel % palette.len()], true)
        }
    }
}

pub fn effective_grid_rows_for_desks(desk_count: usize) -> f64 {
    if desk_count <= 4 {
        GRID_ROWS
    } else {
        let extra_pairs = (desk_count - 4).div_ceil(2);
        GRID_ROWS + (extra_pairs as f64) * 3.0
    }
}

#[derive(Debug, Clone)]
pub struct CharacterSim {
    pub id: String,
    pub display_name: String,
    pub role_short: String,
    pub is_manager: bool,
    pub appearance: CharacterAppearance,
    pub status: AgentStatus,
    pub account_online: bool,
    pub task_title: String,
    pub stage_label: String,
    pub elapsed_text: String,
    pub step_count: u32,
    pub thinking_tokens: u64,
    pub total_tokens: u64,
    pub completed_count: u32,
    pub xp: u64,
    pub level: u32,
    pub pos: (f64, f64),
    pub seat_pos: (f64, f64),
    pub waypoints: VecDeque<(f64, f64)>,
    pub facing: FacingDir,
    pub activity: CharacterActivity,
    pub anim_phase: f64,
    pub celebrate_until: f64,
    pub comm_until: f64,
    pub bubble: Option<(String, f64)>,
    pub next_wander_at: f64,
    pub seated_at_desk: bool,
}

#[derive(Debug, Clone)]
pub struct CommsBeam {
    pub message_id: String,
    pub from_id: String,
    pub to_id: String,
    pub from_pos: (f64, f64),
    pub to_pos: (f64, f64),
    pub tag: String,
    pub color: (f64, f64, f64),
    pub lane: u8,
    pub orb_t: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone)]
pub struct FloatingPopup {
    pub text: String,
    pub gx: f64,
    pub gy: f64,
    pub gz: f64,
    pub age: f64,
    pub duration: f64,
    pub color: (f64, f64, f64),
}

#[derive(Debug, Clone)]
pub struct ConfettiParticle {
    pub gx: f64,
    pub gy: f64,
    pub gz: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    pub age: f64,
    pub life: f64,
    pub color: (f64, f64, f64),
}

#[derive(Debug, Clone, Default)]
pub struct OfficeMetricsSummary {
    pub active_agents: usize,
    pub total_agents: usize,
    pub online_accounts: usize,
    pub total_accounts: usize,
    pub task_stats: TaskStats,
    pub pending_gates: usize,
    pub total_tokens: u64,
    pub longest_runtime_secs: f64,
    pub success_rate: Option<f64>,
    pub cpu_percent: f32,
    pub memory_percent: f32,
    pub disk_percent: f32,
    pub active_pids: usize,
    pub project_name: String,
    pub workflow_title: String,
    pub workflow_stage: Option<WorkflowStage>,
    pub workflow_status: String,
    pub level: u32,
    pub rank_title: String,
    pub xp: u64,
    pub xp_progress: f64,
    pub xp_next: u64,
    pub coins_earned: u64,
    pub available_coins: u64,
    pub unlocked_upgrades: HashSet<String>,
    pub unlocked_achievements: usize,
    pub total_achievements: usize,
}

pub struct OfficeWorld {
    pub manager: CharacterSim,
    pub agents: Vec<CharacterSim>,
    pub desks: Vec<DeskSlot>,
    pub beams: Vec<CommsBeam>,
    pub popups: Vec<FloatingPopup>,
    pub particles: Vec<ConfettiParticle>,
    pub metrics: OfficeMetricsSummary,
    pub selected_target: Option<InteractiveTarget>,
    pub hovered_target: Option<InteractiveTarget>,
    pub hit_boxes: Vec<HitBox>,
    pub camera_zoom: f64,
    pub camera_pan: (f64, f64),
    pub camera_target: Option<((f64, f64), f64)>,
    pub last_viewport_size: (f64, f64),
    pub animations_paused: bool,
    pub show_plates: bool,
    pub show_grid: bool,
    pub time_sec: f64,
    seen_message_ids: HashSet<String>,
    initialized_msgs: bool,
    last_completed_counts: HashMap<String, u32>,
}

impl Default for OfficeWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl OfficeWorld {
    pub fn effective_grid_rows(&self) -> f64 {
        effective_grid_rows_for_desks(self.desks.len())
    }

    pub fn new() -> Self {
        let manager = CharacterSim {
            id: "manager".into(),
            display_name: "Manager HQ".into(),
            role_short: "Orchestrator".into(),
            is_manager: true,
            appearance: CharacterAppearance::manager(),
            status: AgentStatus::Idle,
            account_online: true,
            task_title: "Supervising A2A Operations".into(),
            stage_label: String::new(),
            elapsed_text: "00:00:00".into(),
            step_count: 0,
            thinking_tokens: 0,
            total_tokens: 0,
            completed_count: 0,
            xp: 0,
            level: 1,
            pos: (2.2, 2.7),
            seat_pos: (2.2, 2.7),
            waypoints: VecDeque::new(),
            facing: FacingDir::SE,
            activity: CharacterActivity::SittingIdle,
            anim_phase: 0.0,
            celebrate_until: 0.0,
            comm_until: 0.0,
            bubble: None,
            next_wander_at: now_ts() + 8.0,
            seated_at_desk: true,
        };

        Self {
            manager,
            agents: Vec::new(),
            desks: Vec::new(),
            beams: Vec::new(),
            popups: Vec::new(),
            particles: Vec::new(),
            metrics: OfficeMetricsSummary::default(),
            selected_target: None,
            hovered_target: None,
            hit_boxes: Vec::new(),
            camera_zoom: 1.0,
            camera_pan: (0.0, 0.0),
            camera_target: None,
            last_viewport_size: (900.0, 620.0),
            animations_paused: false,
            show_plates: true,
            show_grid: true,
            time_sec: 0.0,
            seen_message_ids: HashSet::new(),
            initialized_msgs: false,
            last_completed_counts: HashMap::new(),
        }
    }

    pub fn set_camera_target(&mut self, pan: (f64, f64), zoom: f64) {
        self.camera_target = Some((
            (pan.0.clamp(-560.0, 560.0), pan.1.clamp(-520.0, 520.0)),
            zoom.clamp(0.60, 2.0),
        ));
    }

    pub fn reset_camera_smooth(&mut self) {
        self.set_camera_target((0.0, 0.0), 1.0);
    }

    pub fn focus_grid_smooth(&mut self, gx: f64, gy: f64, zoom: f64) {
        let w = self.last_viewport_size.0.max(480.0);
        let h = self.last_viewport_size.1.max(360.0);
        let rows = self.effective_grid_rows();
        let cam_target = IsoCamera::fit_canvas_for_rows(w, h, zoom, 0.0, 0.0, rows);
        let cy_grid = rows * 0.5;
        let pan_x = ((9.0 - cy_grid) - (gx - gy)) * 0.5 * cam_target.tile_w;
        let pan_y = (((9.0 + cy_grid) * 0.5 - 0.6) - (gx + gy) * 0.5) * cam_target.tile_h;
        self.set_camera_target((pan_x, pan_y), zoom);
    }

    pub fn set_camera_preset(&mut self, zone: &str) {
        match zone {
            "all" => self.reset_camera_smooth(),
            "manager" => self.focus_grid_smooth(2.6, 2.7, 1.32),
            "squad" => self.focus_grid_smooth(9.2, 8.2, 1.24),
            "expansion" => {
                let extra: Vec<&DeskSlot> = self.desks.iter().skip(4).collect();
                if extra.is_empty() {
                    let rows = self.effective_grid_rows();
                    self.focus_grid_smooth(9.2, (rows - 2.2).max(11.5), 1.26);
                } else {
                    let n = extra.len() as f64;
                    let ax = extra.iter().map(|d| d.desk_gx).sum::<f64>() / n;
                    let ay = extra.iter().map(|d| d.desk_gy).sum::<f64>() / n;
                    self.focus_grid_smooth(ax, ay, 1.26);
                }
            }
            "server" => self.focus_grid_smooth(15.2, 2.8, 1.35),
            "meeting" => self.focus_grid_smooth(2.9, 10.6, 1.32),
            "relax" => self.focus_grid_smooth(15.3, 10.8, 1.32),
            _ => self.reset_camera_smooth(),
        }
    }

    pub fn focus_agent_camera(&mut self, agent_id: &str) {
        if agent_id == "manager" || agent_id == "admin" {
            let pos = self.manager.pos;
            self.focus_grid_smooth(pos.0, pos.1, 1.32);
            return;
        }
        if let Some(ag) = self.agents.iter().find(|a| a.id == agent_id) {
            let pos = ag.pos;
            self.focus_grid_smooth(pos.0, pos.1, 1.32);
        } else if let Some(d) = self.desks.iter().find(|d| d.agent_id == agent_id) {
            let pos = (d.desk_gx, d.desk_gy);
            self.focus_grid_smooth(pos.0, pos.1, 1.32);
        }
    }

    pub fn clear_beams(&mut self) {
        self.beams.clear();
    }

    fn next_popup_gz(&self, gx: f64, gy: f64, base_gz: f64) -> f64 {
        let nearby = self
            .popups
            .iter()
            .filter(|p| (p.gx - gx).abs() < 1.8 && (p.gy - gy).abs() < 1.8)
            .count();
        base_gz + (nearby as f64) * 0.72
    }

    pub fn spawn_celebration(&mut self, gx: f64, gy: f64, label: &str) {
        let colors = [
            (0.22, 0.88, 1.00),
            (0.42, 0.56, 1.00),
            (0.74, 0.42, 1.00),
            (0.24, 0.94, 0.72),
            (1.00, 0.80, 0.24),
        ];
        for i in 0..18 {
            let ang = (i as f64 / 18.0) * std::f64::consts::TAU;
            let spd = 0.75 + (i % 3) as f64 * 0.35;
            self.particles.push(ConfettiParticle {
                gx,
                gy,
                gz: 1.4,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                vz: 1.6 + (i % 4) as f64 * 0.35,
                age: 0.0,
                life: 1.6 + (i % 3) as f64 * 0.25,
                color: colors[i % colors.len()],
            });
        }
        let gz = self.next_popup_gz(gx, gy, 2.05);
        self.popups.push(FloatingPopup {
            text: label.to_string(),
            gx,
            gy,
            gz,
            age: 0.0,
            duration: 2.6,
            color: (0.36, 0.96, 0.82),
        });
    }

    pub fn spawn_xp_popup(&mut self, gx: f64, gy: f64, text: &str, color: (f64, f64, f64)) {
        let gz = self.next_popup_gz(gx, gy, 1.8);
        self.popups.push(FloatingPopup {
            text: text.to_string(),
            gx,
            gy,
            gz,
            age: 0.0,
            duration: 2.3,
            color,
        });
    }

    /// Synchronize the simulation world with genuine backend state (never fabricated).
    pub fn sync_from_backend(
        &mut self,
        runtime: &AppRuntime,
        sys_snap: Option<&SystemMetricsSnapshot>,
        delta: Option<&ReconcileDelta>,
    ) {
        let now = now_ts();
        let profiles = runtime.db.list_agent_profiles();
        let auths: HashMap<_, _> = runtime
            .db
            .list_auth_profiles()
            .into_iter()
            .map(|a| (a.profile_id.clone(), a))
            .collect();
        let states: HashMap<String, AgentRuntimeState> = runtime
            .sessions
            .list_states()
            .into_iter()
            .map(|s| (s.agent_id.clone(), s))
            .collect();
        let agent_xp_map = runtime.db.agent_xp_map();

        let mut new_desks = Vec::new();
        let mut new_agents = Vec::new();
        let mut active_count = 0usize;
        let mut longest_secs = 0.0f64;

        let existing_map: HashMap<String, CharacterSim> =
            self.agents.drain(..).map(|a| (a.id.clone(), a)).collect();

        for (idx, prof) in profiles.iter().enumerate() {
            let (desk_gx, desk_gy, seat_gx, seat_gy, accent, is_overflow) = workstation_coords(idx);
            new_desks.push(DeskSlot {
                agent_id: prof.agent_id.clone(),
                display_name: prof.display_name.clone(),
                role: prof.role,
                desk_gx,
                desk_gy,
                seat_gx,
                seat_gy,
                accent,
                is_overflow,
            });

            let st = states
                .get(&prof.agent_id)
                .cloned()
                .unwrap_or_else(|| AgentRuntimeState::new(&prof.agent_id));
            if st.status != AgentStatus::Stopped {
                active_count += 1;
            }
            let el = st.elapsed_seconds(now);
            if el > longest_secs {
                longest_secs = el;
            }

            let acct_online = auths
                .get(&prof.auth_profile_id)
                .is_some_and(|a| a.verification_status.is_online())
                || !matches!(
                    prof.provider,
                    crate::models::AiProvider::Agy
                        | crate::models::AiProvider::Codex
                        | crate::models::AiProvider::OpenCode
                );

            let xp = agent_xp_map.get(&prof.agent_id).copied().unwrap_or(0);
            let lvl = crate::game_state::compute_level_info(xp).level;

            let prev_done = self
                .last_completed_counts
                .insert(prof.agent_id.clone(), st.completed_tasks_count);
            let just_completed_task = prev_done.is_some_and(|p| st.completed_tasks_count > p);

            let mut sim = existing_map.get(&prof.agent_id).cloned().unwrap_or_else(|| CharacterSim {
                id: prof.agent_id.clone(),
                display_name: prof.display_name.clone(),
                role_short: prof.role.short_name().into(),
                is_manager: false,
                appearance: CharacterAppearance::for_role(prof.role, idx),
                status: st.status,
                account_online: acct_online,
                task_title: st.current_task_title.clone(),
                stage_label: st.current_stage.clone(),
                elapsed_text: st.format_elapsed(now),
                step_count: st.step_count,
                thinking_tokens: st.thinking_tokens,
                total_tokens: st.total_tokens,
                completed_count: st.completed_tasks_count,
                xp,
                level: lvl,
                pos: (seat_gx, seat_gy),
                seat_pos: (seat_gx, seat_gy),
                waypoints: VecDeque::new(),
                facing: FacingDir::SE,
                activity: CharacterActivity::AwayOffline,
                anim_phase: (idx as f64) * 1.1,
                celebrate_until: 0.0,
                comm_until: 0.0,
                bubble: None,
                next_wander_at: now + 5.0 + (idx as f64) * 2.5,
                seated_at_desk: true,
            });

            sim.display_name = prof.display_name.clone();
            sim.role_short = prof.role.short_name().into();
            sim.status = st.status;
            sim.account_online = acct_online;
            sim.task_title = st.current_task_title.clone();
            sim.stage_label = st.current_stage.clone();
            sim.elapsed_text = st.format_elapsed(now);
            sim.step_count = st.step_count;
            sim.thinking_tokens = st.thinking_tokens;
            sim.total_tokens = st.total_tokens;
            sim.completed_count = st.completed_tasks_count;
            sim.xp = xp;
            sim.level = lvl;
            sim.seat_pos = (seat_gx, seat_gy);

            if just_completed_task {
                sim.celebrate_until = now + 3.6;
                sim.bubble = Some(("Task Done ✓".into(), now + 3.2));
                self.spawn_xp_popup(seat_gx, seat_gy, "+35 XP ✓", (0.34, 0.96, 0.78));
            }

            Self::reconcile_character_behavior(&mut sim, prof, now);
            new_agents.push(sim);
        }

        self.desks = new_desks;
        self.agents = new_agents;

        // Handle explicit XP / workflow / achievement celebrations from GameProgressionEngine
        if let Some(d) = delta {
            for (_, owner, xp_amt) in &d.newly_completed_tasks {
                if let Some(ag) = self.agents.iter_mut().find(|a| a.id == *owner) {
                    ag.celebrate_until = now + 3.6;
                    let pos = ag.pos;
                    self.spawn_xp_popup(pos.0, pos.1, &format!("+{xp_amt} XP"), (0.28, 0.94, 1.0));
                }
            }
            if !d.newly_completed_workflows.is_empty() {
                self.manager.celebrate_until = now + 4.5;
                self.manager.bubble = Some(("Deployment Complete! 🎉".into(), now + 4.2));
                self.spawn_celebration(9.3, 8.5, "WORKFLOW SHIPPED +100 XP!");
                for ag in &mut self.agents {
                    if ag.status != AgentStatus::Stopped {
                        ag.celebrate_until = now + 4.5;
                    }
                }
            }
            if d.newly_unlocked.len() == 1 {
                let ach = &d.newly_unlocked[0];
                self.spawn_celebration(
                    self.manager.pos.0,
                    self.manager.pos.1,
                    &format!("Unlocked: {} (+{} XP)", ach.title, ach.xp_bonus),
                );
            } else if d.newly_unlocked.len() > 1 {
                let total_bonus: u64 = d.newly_unlocked.iter().map(|a| a.xp_bonus).sum();
                self.spawn_celebration(
                    self.manager.pos.0,
                    self.manager.pos.1,
                    &format!(
                        "Unlocked {} Achievements (+{} XP)",
                        d.newly_unlocked.len(),
                        total_bonus
                    ),
                );
            }
        }

        // Sync A2A communication beams from real persisted messages
        let recent_msgs = runtime.db.list_a2a_messages(None, None, 16);
        if !self.initialized_msgs {
            self.initialized_msgs = true;
            for m in &recent_msgs {
                self.seen_message_ids.insert(m.message_id.clone());
                // Show beams for very recent messages (< 12s old) on launch
                if now - m.created_at <= 12.0 {
                    self.add_beam_for_message(m, now);
                }
            }
        } else {
            for m in &recent_msgs {
                if self.seen_message_ids.insert(m.message_id.clone()) {
                    self.add_beam_for_message(m, now);
                }
            }
        }
        self.beams.retain(|b| b.expires_at > now);

        // Update Manager state from real queues & gates
        let task_stats = runtime.db.get_task_stats();
        let pending_gates = runtime.db.list_approval_gates(true).len();
        let workflows = runtime.db.list_workflows(3);
        let latest_wf = workflows.first();

        self.manager.task_title = if pending_gates > 0 {
            format!("{pending_gates} gate(s) awaiting approval")
        } else if let Some(wf) = latest_wf.filter(|w| w.status == "running") {
            format!("Workflow: {}", wf.current_stage.label())
        } else {
            format!("{} active agent(s)", active_count)
        };
        if pending_gates > 0 {
            self.manager.activity = CharacterActivity::Thinking;
            // Walk manager near approval area if not celebrating
            if self.manager.celebrate_until <= now
                && distance(self.manager.pos, (4.4, 3.8)) > 0.25
                && self.manager.waypoints.is_empty()
            {
                self.manager.waypoints = build_aisle_path(self.manager.pos, (4.4, 3.8));
            }
        } else if self.manager.celebrate_until > now {
            self.manager.activity = CharacterActivity::Celebrating;
        } else if active_count > 0 {
            self.manager.activity = CharacterActivity::Typing;
            if distance(self.manager.pos, self.manager.seat_pos) > 0.2 && self.manager.waypoints.is_empty() {
                self.manager.waypoints = build_aisle_path(self.manager.pos, self.manager.seat_pos);
            }
        } else {
            self.manager.activity = CharacterActivity::SittingIdle;
            if distance(self.manager.pos, self.manager.seat_pos) > 0.2 && self.manager.waypoints.is_empty() {
                self.manager.waypoints = build_aisle_path(self.manager.pos, self.manager.seat_pos);
            }
        }

        // Update metrics summary
        let (_, _, _, total_tokens) = runtime.sessions.team_token_totals();
        let lv = runtime.progression.level_info();
        let achs = runtime.progression.list_achievements();
        let unlocked_achs = achs.iter().filter(|a| a.unlocked_at.is_some()).count();
        let unlocked_upgrades: HashSet<String> = runtime.db.list_unlocked_upgrades().into_keys().collect();
        let coins_earned = runtime.progression.total_coins_earned();
        let available_coins = runtime.progression.available_coins();
        let proj_path = runtime.db.get_setting_or("project_path", ".");
        let proj_name = std::path::Path::new(&proj_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Workspace")
            .to_string();

        self.metrics = OfficeMetricsSummary {
            active_agents: active_count,
            total_agents: profiles.len(),
            online_accounts: auths.values().filter(|a| a.verification_status.is_online()).count(),
            total_accounts: auths.len(),
            task_stats,
            pending_gates,
            total_tokens,
            longest_runtime_secs: longest_secs,
            success_rate: runtime.progression.compute_success_rate(),
            cpu_percent: sys_snap.map(|s| s.cpu_percent).unwrap_or(0.0),
            memory_percent: sys_snap.map(|s| s.memory_percent).unwrap_or(0.0),
            disk_percent: sys_snap.map(|s| s.disk_percent).unwrap_or(0.0),
            active_pids: sys_snap.map(|s| s.active_agent_pids).unwrap_or(0),
            project_name: proj_name,
            workflow_title: latest_wf.map(|w| w.title.clone()).unwrap_or_default(),
            workflow_stage: latest_wf.map(|w| w.current_stage),
            workflow_status: latest_wf.map(|w| w.status.clone()).unwrap_or_default(),
            level: lv.level,
            rank_title: lv.rank_title,
            xp: lv.total_xp,
            xp_progress: lv.progress_fraction,
            xp_next: lv.next_level_xp,
            coins_earned,
            available_coins,
            unlocked_upgrades,
            unlocked_achievements: unlocked_achs,
            total_achievements: achs.len(),
        };
    }

    fn reconcile_character_behavior(sim: &mut CharacterSim, prof: &AgentProfile, now: f64) {
        if sim.celebrate_until > now {
            sim.activity = CharacterActivity::Celebrating;
            return;
        }
        match sim.status {
            AgentStatus::Stopped => {
                sim.waypoints.clear();
                sim.pos = sim.seat_pos;
                sim.activity = CharacterActivity::AwayOffline;
                sim.seated_at_desk = false;
            }
            AgentStatus::Running => {
                // Must be at desk working!
                if distance(sim.pos, sim.seat_pos) > 0.18 {
                    if sim.waypoints.is_empty()
                        || distance(*sim.waypoints.back().unwrap(), sim.seat_pos) > 0.25
                    {
                        sim.waypoints = build_aisle_path(sim.pos, sim.seat_pos);
                    }
                    sim.activity = CharacterActivity::Walking;
                    sim.seated_at_desk = false;
                } else {
                    sim.pos = sim.seat_pos;
                    sim.waypoints.clear();
                    sim.facing = FacingDir::SE;
                    sim.seated_at_desk = true;
                    if sim.comm_until > now {
                        sim.activity = CharacterActivity::Communicating;
                    } else if matches!(prof.cli_mode, CliMode::Plan)
                        || sim.stage_label == "plan"
                        || sim.stage_label == "review"
                    {
                        sim.activity = if sim.step_count == 0 {
                            CharacterActivity::Thinking
                        } else {
                            CharacterActivity::ReadingDocs
                        };
                    } else if sim.step_count == 0 {
                        sim.activity = CharacterActivity::Thinking;
                    } else {
                        sim.activity = CharacterActivity::Typing;
                    }
                }
            }
            AgentStatus::Paused | AgentStatus::PausedRateLimit => {
                sim.seated_at_desk = distance(sim.pos, sim.seat_pos) <= 0.22;
                if sim.waypoints.is_empty() {
                    sim.activity = CharacterActivity::Lounging;
                } else {
                    sim.activity = CharacterActivity::Walking;
                }
            }
            AgentStatus::AuthError | AgentStatus::Error => {
                sim.pos = sim.seat_pos;
                sim.waypoints.clear();
                sim.facing = FacingDir::SE;
                sim.seated_at_desk = true;
                sim.activity = CharacterActivity::ErrorAlert;
                if sim.bubble.is_none() {
                    sim.bubble = Some(("! Error / Auth".into(), now + 4.0));
                }
            }
            AgentStatus::Idle => {
                if sim.comm_until > now {
                    sim.activity = CharacterActivity::Communicating;
                    return;
                }
                if !sim.waypoints.is_empty() {
                    sim.activity = CharacterActivity::Walking;
                    sim.seated_at_desk = false;
                    return;
                }
                let at_desk = distance(sim.pos, sim.seat_pos) <= 0.22;
                sim.seated_at_desk = at_desk;
                sim.activity = if at_desk {
                    CharacterActivity::SittingIdle
                } else {
                    CharacterActivity::Lounging
                };

                // Gentle autonomous office life when Idle (stroll to water cooler, planning board, or back to desk)
                if now >= sim.next_wander_at {
                    sim.next_wander_at = now + 9.0 + (sim.anim_phase.abs() % 6.0);
                    let dest = if !at_desk {
                        sim.seat_pos
                    } else {
                        match ((now as usize) + sim.id.len()) % 5 {
                            0 => (15.3, 7.6),  // Water cooler
                            1 => (15.2, 9.1),  // Espresso bar
                            2 => (13.4, 10.9), // Lounge sofa
                            3 => (8.4, 2.9),   // Planning Board / Task Area
                            _ => (3.8, 8.8),   // Meeting Room
                        }
                    };
                    if distance(sim.pos, dest) > 0.3 {
                        sim.waypoints = build_aisle_path(sim.pos, dest);
                        if !sim.waypoints.is_empty() {
                            sim.activity = CharacterActivity::Walking;
                            sim.seated_at_desk = false;
                        }
                    }
                }
            }
        }
    }

    fn add_beam_for_message(&mut self, msg: &A2AMessage, now: f64) {
        let from_pos = self.lookup_entity_pos(&msg.sender_agent_id);
        let targets: Vec<(String, (f64, f64))> = match msg.recipient_agent_id.as_str() {
            "all" => self
                .agents
                .iter()
                .filter(|a| a.id != msg.sender_agent_id)
                .map(|a| (a.id.clone(), a.pos))
                .collect(),
            "all_workers" => self
                .agents
                .iter()
                .filter(|a| a.id != "architect" && a.id != msg.sender_agent_id)
                .map(|a| (a.id.clone(), a.pos))
                .collect(),
            other => vec![(other.to_string(), self.lookup_entity_pos(other))],
        };

        let color = match msg.verdict.as_str() {
            "APPROVED" | "PASS" => (0.24, 0.94, 0.72),
            "FAIL" | "CHANGES_REQUESTED" | "GUARD_OFF" => (1.0, 0.44, 0.42),
            _ => (0.26, 0.84, 1.0),
        };
        let tag = if !msg.verdict.is_empty() && msg.verdict != "INFO" {
            msg.verdict.clone()
        } else {
            msg.message_type.as_str().to_uppercase()
        };

        if let Some(sender) = self.agents.iter_mut().find(|a| a.id == msg.sender_agent_id) {
            sender.comm_until = now + 3.5;
            sender.bubble = Some((format!("→ {}", tag), now + 3.2));
        }

        for (tid, to_pos) in targets {
            if let Some(recip) = self.agents.iter_mut().find(|a| a.id == tid) {
                recip.comm_until = now + 3.5;
            }
            let new_mid = ((from_pos.0 + to_pos.0) * 0.5, (from_pos.1 + to_pos.1) * 0.5);
            let nearby_beams = self
                .beams
                .iter()
                .filter(|b| {
                    let mid = ((b.from_pos.0 + b.to_pos.0) * 0.5, (b.from_pos.1 + b.to_pos.1) * 0.5);
                    (mid.0 - new_mid.0).abs() < 2.2 && (mid.1 - new_mid.1).abs() < 2.2
                })
                .count();
            self.beams.push(CommsBeam {
                message_id: msg.message_id.clone(),
                from_id: msg.sender_agent_id.clone(),
                to_id: tid,
                from_pos,
                to_pos,
                tag: tag.clone(),
                color,
                lane: (nearby_beams % 5) as u8,
                orb_t: 0.0,
                expires_at: now + 6.5,
            });
        }
    }

    fn lookup_entity_pos(&self, id: &str) -> (f64, f64) {
        if id == "admin" || id == "user" || id == "orchestrator" {
            return self.manager.pos;
        }
        if let Some(a) = self.agents.iter().find(|a| a.id == id) {
            return a.pos;
        }
        if let Some(d) = self.desks.iter().find(|d| d.agent_id == id) {
            return (d.desk_gx, d.desk_gy);
        }
        self.manager.pos
    }

    /// Advance character walks, animation timers, beam orbs, popups, and confetti (~30 FPS).
    pub fn tick(&mut self, dt: f64) {
        let dt = dt.clamp(0.001, 0.1);
        if let Some((target_pan, target_zoom)) = self.camera_target {
            let blend = (1.0 - (-dt * 11.0).exp()).clamp(0.05, 1.0);
            self.camera_pan.0 += (target_pan.0 - self.camera_pan.0) * blend;
            self.camera_pan.1 += (target_pan.1 - self.camera_pan.1) * blend;
            self.camera_zoom += (target_zoom - self.camera_zoom) * blend;
            if (target_pan.0 - self.camera_pan.0).abs() < 0.4
                && (target_pan.1 - self.camera_pan.1).abs() < 0.4
                && (target_zoom - self.camera_zoom).abs() < 0.004
            {
                self.camera_pan = target_pan;
                self.camera_zoom = target_zoom;
                self.camera_target = None;
            }
        }
        if self.animations_paused {
            return;
        }
        self.time_sec += dt;
        let now = now_ts();

        Self::step_character(&mut self.manager, dt, now, 2.3);
        for ag in &mut self.agents {
            let spd = if ag.status == AgentStatus::Running { 3.6 } else { 2.0 };
            Self::step_character(ag, dt, now, spd);
        }

        for beam in &mut self.beams {
            beam.orb_t = (beam.orb_t + dt * 0.85) % 1.0;
        }
        self.beams.retain(|b| b.expires_at > now);

        for p in &mut self.popups {
            p.age += dt;
            p.gz += dt * 0.55;
        }
        self.popups.retain(|p| p.age < p.duration);

        for pt in &mut self.particles {
            pt.age += dt;
            pt.gx += pt.vx * dt;
            pt.gy += pt.vy * dt;
            pt.gz = (pt.gz + pt.vz * dt).max(0.05);
            pt.vz -= 4.2 * dt;
        }
        self.particles.retain(|p| p.age < p.life);
    }

    fn step_character(ch: &mut CharacterSim, dt: f64, now: f64, speed: f64) {
        ch.anim_phase += dt * match ch.activity {
            CharacterActivity::Typing => 10.0,
            CharacterActivity::Walking => 8.5,
            CharacterActivity::Celebrating => 9.0,
            _ => 2.6,
        };
        if let Some((_, until)) = ch.bubble
            && now > until
        {
            ch.bubble = None;
        }
        if ch.celebrate_until > 0.0 && now > ch.celebrate_until {
            ch.celebrate_until = 0.0;
        }

        if let Some(&wp) = ch.waypoints.front() {
            let dx = wp.0 - ch.pos.0;
            let dy = wp.1 - ch.pos.1;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= speed * dt {
                ch.pos = wp;
                ch.waypoints.pop_front();
                if ch.waypoints.is_empty() && distance(ch.pos, ch.seat_pos) <= 0.2 {
                    ch.facing = FacingDir::SE;
                    ch.seated_at_desk = true;
                }
            } else {
                ch.pos.0 += (dx / dist) * speed * dt;
                ch.pos.1 += (dy / dist) * speed * dt;
                ch.facing = if dx.abs() >= dy.abs() {
                    if dx >= 0.0 { FacingDir::SE } else { FacingDir::NW }
                } else if dy >= 0.0 {
                    FacingDir::SW
                } else {
                    FacingDir::NE
                };
                ch.activity = CharacterActivity::Walking;
                ch.seated_at_desk = false;
            }
        }
    }

    pub fn pick_target(&self, sx: f64, sy: f64) -> Option<(InteractiveTarget, String)> {
        // Hit boxes are stored in draw order (back-to-front); search reverse for front-most hit!
        for hb in self.hit_boxes.iter().rev() {
            if sx >= hb.min_x && sx <= hb.max_x && sy >= hb.min_y && sy <= hb.max_y {
                return Some((hb.target.clone(), hb.tooltip.clone()));
            }
        }
        None
    }
}

pub fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

/// Simple aisle-aware waypoint router so agents walk through corridors instead of cutting across furniture.
pub fn build_aisle_path(from: (f64, f64), to: (f64, f64)) -> VecDeque<(f64, f64)> {
    let mut path = VecDeque::new();
    if distance(from, to) < 0.25 {
        return path;
    }
    // Corridor Spine along gy = 4.6 (between upper rooms and IT dept) and gx = 12.6 (east aisle)
    let aisle_y = 4.6;
    let needs_corridor = (from.1 > 5.4 && to.1 < 5.0)
        || (from.1 < 5.0 && to.1 > 5.4)
        || (from.0 < 5.5 && to.0 > 6.0)
        || (from.0 > 6.0 && to.0 < 5.5)
        || (from.0 > 12.8 && to.0 < 12.2)
        || (from.0 < 12.2 && to.0 > 12.8);

    if needs_corridor {
        // Step out to nearest horizontal/vertical aisle
        if (from.1 - aisle_y).abs() > 0.6 && from.0 > 5.5 && from.0 < 12.8 {
            let aisle_x = if from.0 < 9.2 { 5.7 } else { 12.4 };
            path.push_back((aisle_x, from.1));
            path.push_back((aisle_x, aisle_y));
        } else {
            path.push_back((from.0.clamp(5.7, 12.5), aisle_y));
        }
        if to.1 > 5.4 && to.0 > 5.8 && to.0 < 12.5 {
            let dest_aisle_x = if to.0 < 9.2 { 5.7 } else { 12.4 };
            path.push_back((dest_aisle_x, aisle_y));
            path.push_back((dest_aisle_x, to.1));
        } else if to.0 > 13.0 {
            path.push_back((12.8, aisle_y));
            path.push_back((12.8, to.1));
        } else if to.0 < 5.4 {
            path.push_back((5.6, aisle_y));
            path.push_back((5.6, to.1));
        } else {
            path.push_back((to.0, aisle_y));
        }
    }
    path.push_back(to);
    path
}
