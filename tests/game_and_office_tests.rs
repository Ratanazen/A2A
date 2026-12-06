use gtk4::cairo;
use neo_a2a::game_state::compute_level_info;
use neo_a2a::models::*;
use neo_a2a::runtime::AppRuntime;
use neo_a2a::ui::office_renderer::render_office;
use neo_a2a::ui::office_sim::{
    CharacterActivity, CharacterAppearance, InteractiveTarget, IsometricMap, OfficeWorld,
};
use neo_a2a::ui::pixel_sprites::{PixelSpriteAtlas, SPRITE_H, SPRITE_W, SpritePose};
use std::collections::HashMap;
use tempfile::TempDir;

#[test]
fn xp_coins_achievements_and_upgrades_are_real_and_idempotent() {
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    // Initially zero XP, Coins, Level 1, and None success rate
    assert_eq!(rt.progression.level_info().level, 1);
    assert_eq!(rt.progression.level_info().total_xp, 0);
    assert_eq!(rt.progression.available_coins(), 0);
    assert_eq!(rt.progression.compute_success_rate(), None);

    // Failed/cancelled/pending tasks must NOT award XP or Coins
    let failed_task = rt
        .db
        .create_task(TaskRecord {
            task_id: new_id("TSK"),
            title: "Failed build".into(),
            description: "fail test".into(),
            shared_instructions: String::new(),
            acceptance_criteria: String::new(),
            priority: 50,
            owner_agent_id: "developer".into(),
            target_role: AgentRole::Developer,
            workflow_id: None,
            workflow_stage: String::new(),
            status: TaskStatus::Pending,
            require_approval: false,
            timeout_seconds: 60,
            max_retries: 0,
            retry_count: 0,
            dependencies: Vec::new(),
            project_path: proj.path().to_string_lossy().into_owned(),
            worktree_path: String::new(),
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
            started_at: None,
            completed_at: None,
        })
        .unwrap();
    rt.db
        .fail_or_retry_task(&failed_task.task_id, "Compile failed", false, false);
    let d0 = rt.progression.reconcile_from_backend();
    assert_eq!(d0.xp_gained, 0);
    assert_eq!(d0.coins_gained, 0);
    assert_eq!(rt.progression.compute_success_rate(), Some(0.0));

    // Completing a real task awards +35 XP, +15 Coins, and unlocks "first_spark" (+25 XP, +12 Coins)
    let ok_task = rt
        .db
        .create_task(TaskRecord {
            task_id: new_id("TSK"),
            title: "Implement health endpoint".into(),
            description: "add /health".into(),
            shared_instructions: String::new(),
            acceptance_criteria: String::new(),
            priority: 50,
            owner_agent_id: "developer".into(),
            target_role: AgentRole::Developer,
            workflow_id: None,
            workflow_stage: String::new(),
            status: TaskStatus::Pending,
            require_approval: false,
            timeout_seconds: 60,
            max_retries: 1,
            retry_count: 0,
            dependencies: Vec::new(),
            project_path: proj.path().to_string_lossy().into_owned(),
            worktree_path: String::new(),
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
            started_at: None,
            completed_at: None,
        })
        .unwrap();
    rt.db
        .complete_task(&ok_task.task_id, "Added /health cleanly", "conv-1")
        .unwrap();

    let d1 = rt.progression.reconcile_from_backend();
    assert_eq!(d1.xp_gained, 60); // 35 task + 25 first_spark
    assert_eq!(d1.coins_gained, 27); // 15 task + 12 achievement bonus
    assert_eq!(rt.progression.available_coins(), 27);
    assert_eq!(rt.progression.compute_success_rate(), Some(50.0));
    assert!(d1.newly_unlocked.iter().any(|a| a.id == "first_spark"));

    // Idempotent second reconcile awards nothing extra
    let d2 = rt.progression.reconcile_from_backend();
    assert_eq!(d2.xp_gained, 0);
    assert_eq!(d2.coins_gained, 0);

    // Purchasing an upgrade requiring 30 coins fails with 27 coins
    assert!(rt.progression.purchase_upgrade("holo_meeting_core").is_err());

    // Record an A2A message (unlocks a2a_bridge: +5 XP + 25 XP, +3 Coins + 12 Coins = +15 Coins -> total 42 Coins)
    rt.db
        .record_a2a_message(&A2AMessage {
            message_id: new_id("MSG"),
            workflow_id: None,
            task_id: Some(ok_task.task_id),
            sender_agent_id: "architect".into(),
            recipient_agent_id: "developer".into(),
            message_type: MessageType::Handoff,
            verdict: "APPROVED".into(),
            summary: "Plan handed off cleanly".into(),
            details: "Clean architecture".into(),
            git_diff_stat: String::new(),
            modified_files: Vec::new(),
            evidence: HashMap::new(),
            created_at: now_ts(),
        })
        .unwrap();

    let d3 = rt.progression.reconcile_from_backend();
    assert!(d3.coins_gained >= 15);
    let coins_before = rt.progression.available_coins();
    assert!(coins_before >= 30);
    assert!(rt.progression.purchase_upgrade("holo_meeting_core").unwrap());
    assert!(
        rt.progression
            .list_upgrades()
            .into_iter()
            .any(|u| u.id == "holo_meeting_core" && u.unlocked_at.is_some())
    );
    assert_eq!(rt.progression.available_coins(), coins_before - 30);

    // Verify level calculation curve
    let lv = compute_level_info(120);
    assert_eq!(lv.level, 2);
    assert_eq!(lv.rank_title, "Agile Studio");

    // Verify zero-secret SQLite invariant still guards XP ledger
    assert!(
        rt.db
            .award_reward_once(
                "bad:1",
                "architect",
                10,
                5,
                "AIzaSyDummyGoogleApiKey1234567890abcdef"
            )
            .is_err()
    );

    rt.shutdown();
}

#[test]
fn isometric_map_pixel_sprites_and_office_rendering_work() {
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    // 1. Isometric projection round-trip
    let cam = IsometricMap::fit_canvas(1280.0, 800.0, 1.0, 0.0, 0.0);
    let (sx, sy) = cam.to_screen(8.5, 6.25, 0.0);
    let (gx, gy) = cam.to_grid(sx, sy);
    assert!((gx - 8.5).abs() < 1e-6);
    assert!((gy - 6.25).abs() < 1e-6);

    // 2. PixelSpriteAtlas builds crisp 24x30 V2 surfaces for every pose
    let mut atlas = PixelSpriteAtlas::default();
    let app = CharacterAppearance::for_role(AgentRole::Developer, 1);
    for pose in [
        SpritePose::Idle0,
        SpritePose::Idle1,
        SpritePose::SitIdle0,
        SpritePose::SitIdle1,
        SpritePose::Walk0,
        SpritePose::Walk1,
        SpritePose::Walk2,
        SpritePose::Walk3,
        SpritePose::Work0,
        SpritePose::Work1,
        SpritePose::Work2,
        SpritePose::Read0,
        SpritePose::Read1,
        SpritePose::Think,
        SpritePose::Comm,
        SpritePose::Complete,
        SpritePose::Error,
        SpritePose::Lounge,
    ] {
        let surf = atlas.get_character_sprite("developer", &app, pose);
        assert_eq!(surf.width(), SPRITE_W);
        assert_eq!(surf.height(), SPRITE_H);
    }

    // 3. OfficeWorld syncs real backend states + Error state + renders offscreen with clickable hit boxes
    let mut world = OfficeWorld::new();
    world.sync_from_backend(&rt, None, None);
    assert_eq!(world.agents.len(), 4);
    assert_eq!(world.desks.len(), 4);
    assert!(
        world
            .agents
            .iter()
            .all(|a| a.activity == CharacterActivity::AwayOffline)
    );

    // Start architect cleanly so it appears active in the office
    rt.tokio_rt
        .block_on(rt.sessions.start_agent("architect"))
        .unwrap();
    world.sync_from_backend(&rt, None, None);
    let arch = world.agents.iter().find(|a| a.id == "architect").unwrap();
    assert_eq!(arch.status, AgentStatus::Idle);
    assert_eq!(arch.activity, CharacterActivity::SittingIdle);

    // Advance animation ticks
    for _ in 0..10 {
        world.tick(0.033);
    }

    // Offscreen Cairo render populates hit boxes for Manager, Desks, Agents, Meeting Room, Server Room, Board
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1280, 800).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    render_office(&cr, 1280, 800, &mut world, &mut atlas);
    assert!(!world.hit_boxes.is_empty());
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::ManagerDesk)
    );
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::MeetingRoom)
    );
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::ServerRoom)
    );
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::ProjectBoard)
    );
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::AgentDesk("architect".into()))
    );
    assert!(
        world
            .hit_boxes
            .iter()
            .any(|h| h.target == InteractiveTarget::AgentCharacter("architect".into()))
    );

    // Verify picking works on the architect character hitbox center
    let arch_hb = world
        .hit_boxes
        .iter()
        .find(|h| h.target == InteractiveTarget::AgentCharacter("architect".into()))
        .unwrap()
        .clone();
    let picked = world.pick_target(
        (arch_hb.min_x + arch_hb.max_x) * 0.5,
        (arch_hb.min_y + arch_hb.max_y) * 0.5,
    );
    assert!(picked.is_some());

    // V2 clean-view layer toggles (hide grid & plates) still render safely and preserve hit boxes
    world.show_grid = false;
    world.show_plates = false;
    render_office(&cr, 1280, 800, &mut world, &mut atlas);
    assert!(!world.hit_boxes.is_empty());

    rt.shutdown();
}

#[test]
fn agents_5_plus_expansion_desks_do_not_overlap_and_render() {
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    for pos in 5..=8 {
        let p = AgentProfile {
            agent_id: format!("agent-custom-{pos}"),
            role: match pos % 4 {
                0 => AgentRole::Reviewer,
                1 => AgentRole::Architect,
                2 => AgentRole::Developer,
                _ => AgentRole::Tester,
            },
            display_name: format!("Agent {pos} – Expansion Worker"),
            provider: AiProvider::Codex,
            cli_binary: "codex".into(),
            extra_args: String::new(),
            position: pos,
            is_custom: true,
            model: "gpt-5.6-luna".into(),
            cli_mode: CliMode::AcceptEdits,
            effort: EffortLevel::Medium,
            sandbox: true,
            auth_profile_id: "account-b".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: "Work cleanly in expansion wing.".into(),
            isolate_worktree: true,
            enabled: true,
        };
        rt.db.insert_agent_at_position(p, pos).unwrap();
    }

    let mut world = OfficeWorld::new();
    world.sync_from_backend(&rt, None, None);
    assert_eq!(world.desks.len(), 8);
    assert_eq!(world.agents.len(), 8);
    assert_eq!(world.effective_grid_rows(), 20.0);

    // Every workstation coordinate must be pairwise distinct (zero overlap for Agents 5..8+)
    let mut coords = std::collections::HashSet::new();
    for d in &world.desks {
        let key = ((d.desk_gx * 100.0).round() as i64, (d.desk_gy * 100.0).round() as i64);
        assert!(coords.insert(key), "overlapping desk at ({}, {})", d.desk_gx, d.desk_gy);
    }

    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1280, 900).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    let mut atlas = PixelSpriteAtlas::default();
    render_office(&cr, 1280, 900, &mut world, &mut atlas);
    for pos in 5..=8 {
        let id = format!("agent-custom-{pos}");
        assert!(
            world.hit_boxes.iter().any(|h| h.target == InteractiveTarget::AgentDesk(id.clone())),
            "missing desk hitbox for Agent {pos}"
        );
    }

    rt.shutdown();
}

#[test]
fn office_popups_stagger_and_smooth_camera_presets_converge() {
    let mut world = OfficeWorld::new();
    world.spawn_celebration(2.2, 2.7, "First");
    world.spawn_celebration(2.2, 2.7, "Second");
    world.spawn_xp_popup(2.2, 2.7, "+35 XP", (0.3, 0.9, 0.8));

    assert_eq!(world.popups.len(), 3);
    assert!(
        world.popups[1].gz > world.popups[0].gz + 0.5,
        "nearby popups must stagger vertically"
    );
    assert!(
        world.popups[2].gz > world.popups[1].gz + 0.3,
        "third nearby popup must also stagger cleanly"
    );

    world.set_camera_preset("manager");
    assert!(world.camera_target.is_some());
    for _ in 0..80 {
        world.tick(0.033);
    }
    assert!(
        (world.camera_zoom - 1.32).abs() < 0.02,
        "camera should converge smoothly to manager preset zoom, got {}",
        world.camera_zoom
    );

    let t_before = world.time_sec;
    world.animations_paused = true;
    world.tick(0.033);
    assert_eq!(world.time_sec, t_before, "paused animations must freeze sim clock");

    world.clear_beams();
    assert!(world.beams.is_empty());
}
