//! V2 High-Craft Cairo 2D Pixel-Art Isometric Office Renderer (Blue / Navy / Cyan / Purple palette).
//! Renders extruded floor dioramas, wood/carpet/antistatic zone flooring, framed pixel paintings,
//! multi-part furniture, live code monitors, server rack cable conduits, 24x30 RPG pixel sprites,
//! A2A beams, speech bubbles, particles, and depth-sorted hit boxes.

use crate::models::{AgentRole, AgentStatus, WorkflowStage};
use crate::ui::office_sim::{
    CharacterActivity, CharacterSim, DeskSlot, FacingDir, HitBox, InteractiveTarget, IsoCamera,
    OfficeWorld,
};
use crate::ui::pixel_sprites::{PixelSpriteAtlas, SPRITE_H, SPRITE_W, SpritePose};
use gtk4::cairo;
use std::f64::consts::PI;

pub struct PixelCharacter;
pub struct ManagerDesk;
pub struct AgentWorkstation;
pub struct MeetingRoom;
pub struct ServerRoom;
pub struct TaskBoard;

enum SceneItem<'a> {
    ExecutiveDesk { gx: f64, gy: f64 },
    ApprovalPodium { gx: f64, gy: f64 },
    TaskKiosk { gx: f64, gy: f64 },
    StorageUnit { gx: f64, gy: f64 },
    Bookshelf { gx: f64, gy: f64, along_y: bool },
    Plant { gx: f64, gy: f64, scale: f64 },
    ServerRack { gx: f64, gy: f64, rack_idx: usize },
    MeetingTable { gx: f64, gy: f64 },
    WaterCooler { gx: f64, gy: f64 },
    CoffeeBar { gx: f64, gy: f64 },
    LoungeSofa { gx: f64, gy: f64 },
    LoungeCoffeeTable { gx: f64, gy: f64 },
    ArcadeUpgrade { gx: f64, gy: f64 },
    TrophyUpgrade { gx: f64, gy: f64 },
    AgentChair { desk: &'a DeskSlot, occupied: bool },
    AgentDesk { desk: &'a DeskSlot, status: AgentStatus, hovered: bool, selected: bool },
    Character { ch: &'a CharacterSim, hovered: bool, selected: bool },
}

impl<'a> SceneItem<'a> {
    fn depth(&self) -> f64 {
        match self {
            Self::ExecutiveDesk { gx, gy } => gx + gy + 0.16,
            Self::ApprovalPodium { gx, gy } => gx + gy + 0.05,
            Self::TaskKiosk { gx, gy } => gx + gy + 0.05,
            Self::StorageUnit { gx, gy } => gx + gy + 0.05,
            Self::Bookshelf { gx, gy, .. } => gx + gy,
            Self::Plant { gx, gy, .. } => gx + gy + 0.02,
            Self::ServerRack { gx, gy, .. } => gx + gy + 0.05,
            Self::MeetingTable { gx, gy } => gx + gy + 0.04,
            Self::WaterCooler { gx, gy } => gx + gy,
            Self::CoffeeBar { gx, gy } => gx + gy,
            Self::LoungeSofa { gx, gy } => gx + gy + 0.04,
            Self::LoungeCoffeeTable { gx, gy } => gx + gy + 0.08,
            Self::ArcadeUpgrade { gx, gy } => gx + gy + 0.05,
            Self::TrophyUpgrade { gx, gy } => gx + gy + 0.05,
            Self::AgentChair { desk, .. } => desk.seat_gx + desk.seat_gy - 0.14,
            Self::AgentDesk { desk, .. } => desk.desk_gx + desk.desk_gy + 0.18,
            Self::Character { ch, .. } => ch.pos.0 + ch.pos.1 + if ch.seated_at_desk { 0.04 } else { 0.24 },
        }
    }
}

pub fn render_office(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    world: &mut OfficeWorld,
    atlas: &mut PixelSpriteAtlas,
) {
    let w = width.max(1) as f64;
    let h = height.max(1) as f64;
    world.last_viewport_size = (w, h);
    let grid_rows = world.effective_grid_rows();
    let cam = IsoCamera::fit_canvas_for_rows(
        w,
        h,
        world.camera_zoom,
        world.camera_pan.0,
        world.camera_pan.1,
        grid_rows,
    );
    let mut out_boxes: Vec<HitBox> = Vec::with_capacity(32);

    // 1. Ambient Night-Studio Sky Backdrop & Radial Glow
    let bg = cairo::LinearGradient::new(0.0, 0.0, 0.0, h);
    bg.add_color_stop_rgb(0.0, 0.028, 0.045, 0.110);
    bg.add_color_stop_rgb(0.50, 0.048, 0.075, 0.175);
    bg.add_color_stop_rgb(1.0, 0.024, 0.036, 0.090);
    let _ = cr.set_source(&bg);
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();

    // Subtle crisp background starlight/cyber grid dots around perimeter
    cr.set_source_rgba(0.32, 0.72, 1.0, 0.12);
    for i in 0..24 {
        let sx = ((i * 137 + 41) as f64 % 100.0) / 100.0 * w;
        let sy = ((i * 89 + 19) as f64 % 85.0) / 100.0 * h;
        cr.rectangle(sx, sy, 2.0, 2.0);
        let _ = cr.fill();
    }

    let (cx, cy) = cam.to_screen(9.0, 7.0, 0.0);
    let halo = cairo::RadialGradient::new(cx, cy, 20.0, cx, cy, cam.tile_w * 10.5);
    halo.add_color_stop_rgba(0.0, 0.14, 0.48, 0.96, 0.22);
    halo.add_color_stop_rgba(0.55, 0.34, 0.22, 0.80, 0.10);
    halo.add_color_stop_rgba(1.0, 0.03, 0.05, 0.12, 0.0);
    let _ = cr.set_source(&halo);
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();

    // 2. Stepped Diorama Floor Slab, Wood/Carpet/Anti-Static Zones & Lighting Pools
    draw_floor_and_zones(cr, &cam, world, &mut out_boxes);

    // 3. Extruded Architectural Walls, Columns, Framed Pixel Art & Live Wall Displays
    draw_back_walls_and_displays(cr, &cam, world, &mut out_boxes);

    // 4. Collect & Depth-Sort Furniture + Animated RPG Characters
    let mut items: Vec<SceneItem<'_>> = Vec::with_capacity(56);

    // Manager office furniture
    items.push(SceneItem::Plant { gx: 0.90, gy: 0.90, scale: 1.05 });
    items.push(SceneItem::Bookshelf { gx: 0.55, gy: 2.2, along_y: true });
    items.push(SceneItem::Bookshelf { gx: 0.55, gy: 4.0, along_y: true });
    items.push(SceneItem::ExecutiveDesk { gx: 3.3, gy: 2.7 });
    items.push(SceneItem::ApprovalPodium { gx: 5.05, gy: 4.05 });
    items.push(SceneItem::Plant { gx: 5.55, gy: 1.05, scale: 0.92 });

    // Task Kiosk & Storage/Equipment
    items.push(SceneItem::TaskKiosk { gx: 8.4, gy: 2.35 });
    items.push(SceneItem::StorageUnit { gx: 11.1, gy: 1.5 });
    items.push(SceneItem::Plant { gx: 12.05, gy: 3.7, scale: 0.88 });

    // Server Room
    for i in 0..3 {
        items.push(SceneItem::ServerRack {
            gx: 13.7 + (i as f64) * 1.25,
            gy: 1.45,
            rack_idx: i,
        });
    }
    items.push(SceneItem::ServerRack { gx: 16.4, gy: 3.4, rack_idx: 3 });

    // Meeting Room
    items.push(SceneItem::MeetingTable { gx: 2.95, gy: 9.3 });
    items.push(SceneItem::Plant { gx: 1.05, gy: 12.2, scale: 1.0 });
    items.push(SceneItem::Bookshelf { gx: 0.55, gy: 10.9, along_y: true });

    // Relaxation Area
    items.push(SceneItem::WaterCooler { gx: 16.4, gy: 7.2 });
    items.push(SceneItem::CoffeeBar { gx: 16.2, gy: 9.1 });
    items.push(SceneItem::LoungeSofa { gx: 14.5, gy: 11.2 });
    items.push(SceneItem::LoungeCoffeeTable { gx: 13.4, gy: 11.2 });
    items.push(SceneItem::Bookshelf { gx: 16.7, gy: 11.9, along_y: true });
    items.push(SceneItem::Plant { gx: 16.7, gy: 6.45, scale: 0.86 });
    items.push(SceneItem::Plant { gx: 13.5, gy: 12.7, scale: 0.92 });

    // Optional Purchased Coin Upgrades
    if world.metrics.unlocked_upgrades.contains("cyber_arcade") {
        items.push(SceneItem::ArcadeUpgrade { gx: 14.1, gy: 7.35 });
    }
    if world.metrics.unlocked_upgrades.contains("trophy_pedestal") {
        items.push(SceneItem::TrophyUpgrade { gx: 1.45, gy: 4.65 });
    }

    // IT Department Desks & Chairs
    for d in &world.desks {
        let ch_opt = world.agents.iter().find(|a| a.id == d.agent_id);
        let occupied = ch_opt.is_some_and(|c| c.seated_at_desk && c.status != AgentStatus::Stopped);
        let status = ch_opt.map(|c| c.status).unwrap_or(AgentStatus::Stopped);
        let hovered = world.hovered_target.as_ref().and_then(|t| t.agent_id()) == Some(d.agent_id.as_str());
        let selected = world.selected_target.as_ref().and_then(|t| t.agent_id()) == Some(d.agent_id.as_str());
        items.push(SceneItem::AgentChair { desk: d, occupied });
        items.push(SceneItem::AgentDesk { desk: d, status, hovered, selected });
    }

    // Characters
    let mgr_hov = matches!(world.hovered_target, Some(InteractiveTarget::ManagerDesk));
    let mgr_sel = matches!(world.selected_target, Some(InteractiveTarget::ManagerDesk));
    items.push(SceneItem::Character {
        ch: &world.manager,
        hovered: mgr_hov,
        selected: mgr_sel,
    });
    for ag in &world.agents {
        if ag.status == AgentStatus::Stopped {
            continue;
        }
        let hov = world.hovered_target.as_ref().and_then(|t| t.agent_id()) == Some(ag.id.as_str());
        let sel = world.selected_target.as_ref().and_then(|t| t.agent_id()) == Some(ag.id.as_str());
        items.push(SceneItem::Character { ch: ag, hovered: hov, selected: sel });
    }

    items.sort_by(|a, b| a.depth().partial_cmp(&b.depth()).unwrap_or(std::cmp::Ordering::Equal));

    for item in items {
        match item {
            SceneItem::ExecutiveDesk { gx, gy } => draw_executive_desk(cr, &cam, world, &mut out_boxes, gx, gy),
            SceneItem::ApprovalPodium { gx, gy } => draw_approval_podium(cr, &cam, world, &mut out_boxes, gx, gy),
            SceneItem::TaskKiosk { gx, gy } => draw_task_kiosk(cr, &cam, world, &mut out_boxes, gx, gy),
            SceneItem::StorageUnit { gx, gy } => draw_storage_unit(cr, &cam, &mut out_boxes, gx, gy),
            SceneItem::Bookshelf { gx, gy, along_y } => draw_bookshelf(cr, &cam, gx, gy, along_y),
            SceneItem::Plant { gx, gy, scale } => draw_plant(cr, &cam, gx, gy, scale),
            SceneItem::ServerRack { gx, gy, rack_idx } => draw_server_rack(cr, &cam, world, gx, gy, rack_idx),
            SceneItem::MeetingTable { gx, gy } => draw_meeting_table(cr, &cam, world, gx, gy),
            SceneItem::WaterCooler { gx, gy } => draw_water_cooler(cr, &cam, world, gx, gy),
            SceneItem::CoffeeBar { gx, gy } => draw_coffee_bar(cr, &cam, world, gx, gy),
            SceneItem::LoungeSofa { gx, gy } => draw_lounge_sofa(cr, &cam, gx, gy),
            SceneItem::LoungeCoffeeTable { gx, gy } => draw_lounge_coffee_table(cr, &cam, gx, gy),
            SceneItem::ArcadeUpgrade { gx, gy } => draw_arcade_cabinet(cr, &cam, world, gx, gy),
            SceneItem::TrophyUpgrade { gx, gy } => draw_trophy_pedestal(cr, &cam, world, gx, gy),
            SceneItem::AgentChair { desk, occupied } => draw_swivel_chair(cr, &cam, desk.seat_gx, desk.seat_gy, desk.accent, occupied),
            SceneItem::AgentDesk { desk, status, hovered, selected } => {
                draw_agent_workstation(cr, &cam, world, &mut out_boxes, desk, status, hovered, selected)
            }
            SceneItem::Character { ch, hovered, selected } => {
                draw_pixel_character(cr, &cam, world, atlas, &mut out_boxes, ch, hovered, selected)
            }
        }
    }

    // 5. Overhead Server Cable Conduits & Glass Partitions with Architectural Mullions
    draw_server_cable_trays(cr, &cam, world);
    draw_glass_partitions(cr, &cam);

    // 6. Floating Desk Status Plates & Zone Labels (toggleable)
    if world.show_plates {
        draw_workstation_plates(cr, &cam, world);
        draw_zone_labels(cr, &cam, world);
    }

    // 7. Animated A2A Communication Beams (multi-orb + target pulse rings)
    draw_comms_beams(cr, &cam, world);

    // 8. Confetti Particles & Floating XP Popups
    draw_particles_and_popups(cr, &cam, world);

    world.hit_boxes = out_boxes;
}

fn draw_iso_quad(
    cr: &cairo::Context,
    cam: &IsoCamera,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z: f64,
) {
    let (ax, ay) = cam.to_screen(x0, y0, z);
    let (bx, by) = cam.to_screen(x1, y0, z);
    let (cx, cy) = cam.to_screen(x1, y1, z);
    let (dx, dy) = cam.to_screen(x0, y1, z);
    cr.move_to(ax, ay);
    cr.line_to(bx, by);
    cr.line_to(cx, cy);
    cr.line_to(dx, dy);
    cr.close_path();
}

#[allow(clippy::too_many_arguments)]
fn draw_iso_box(
    cr: &cairo::Context,
    cam: &IsoCamera,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z0: f64,
    z1: f64,
    top_col: (f64, f64, f64, f64),
    left_col: (f64, f64, f64, f64),
    right_col: (f64, f64, f64, f64),
    outline_alpha: f64,
) {
    let (t_n_x, t_n_y) = cam.to_screen(x0, y0, z1);
    let (t_e_x, t_e_y) = cam.to_screen(x1, y0, z1);
    let (t_s_x, t_s_y) = cam.to_screen(x1, y1, z1);
    let (t_w_x, t_w_y) = cam.to_screen(x0, y1, z1);

    let (b_e_x, b_e_y) = cam.to_screen(x1, y0, z0);
    let (b_s_x, b_s_y) = cam.to_screen(x1, y1, z0);
    let (b_w_x, b_w_y) = cam.to_screen(x0, y1, z0);

    // Left visible face (SW facing)
    cr.move_to(t_w_x, t_w_y);
    cr.line_to(t_s_x, t_s_y);
    cr.line_to(b_s_x, b_s_y);
    cr.line_to(b_w_x, b_w_y);
    cr.close_path();
    cr.set_source_rgba(left_col.0, left_col.1, left_col.2, left_col.3);
    let _ = cr.fill_preserve();
    if outline_alpha > 0.0 {
        cr.set_source_rgba(0.03, 0.06, 0.14, outline_alpha);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }

    // Right visible face (SE facing)
    cr.move_to(t_e_x, t_e_y);
    cr.line_to(t_s_x, t_s_y);
    cr.line_to(b_s_x, b_s_y);
    cr.line_to(b_e_x, b_e_y);
    cr.close_path();
    cr.set_source_rgba(right_col.0, right_col.1, right_col.2, right_col.3);
    let _ = cr.fill_preserve();
    if outline_alpha > 0.0 {
        cr.set_source_rgba(0.03, 0.06, 0.14, outline_alpha);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }

    // Top face
    cr.move_to(t_n_x, t_n_y);
    cr.line_to(t_e_x, t_e_y);
    cr.line_to(t_s_x, t_s_y);
    cr.line_to(t_w_x, t_w_y);
    cr.close_path();
    cr.set_source_rgba(top_col.0, top_col.1, top_col.2, top_col.3);
    let _ = cr.fill_preserve();
    if outline_alpha > 0.0 {
        cr.set_source_rgba(0.30, 0.68, 1.0, outline_alpha * 0.45);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }
}

fn draw_shadow_ellipse(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64, rx_tiles: f64, ry_tiles: f64, alpha: f64) {
    let (sx, sy) = cam.to_screen(gx, gy, 0.0);
    let rx = rx_tiles * cam.tile_w * 0.52;
    let ry = ry_tiles * cam.tile_h * 0.52;
    let _ = cr.save();
    cr.translate(sx, sy);
    cr.scale(1.0, ry / rx.max(1.0));
    cr.arc(0.0, 0.0, rx.max(1.0), 0.0, 2.0 * PI);
    cr.set_source_rgba(0.01, 0.02, 0.06, alpha);
    let _ = cr.fill();
    let _ = cr.restore();
}

fn draw_floor_and_zones(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
) {
    let grid_rows = world.effective_grid_rows();
    let max_row_i = grid_rows.ceil() as i32;

    // Lower shadow foundation lip
    draw_iso_box(
        cr,
        cam,
        -0.1,
        -0.1,
        18.1,
        grid_rows + 0.1,
        -0.58,
        -0.42,
        (0.03, 0.05, 0.11, 1.0),
        (0.02, 0.04, 0.09, 1.0),
        (0.015, 0.03, 0.075, 1.0),
        0.5,
    );

    // Base extruded studio floor platform
    draw_iso_box(
        cr,
        cam,
        0.0,
        0.0,
        18.0,
        grid_rows,
        -0.42,
        0.0,
        (0.075, 0.115, 0.220, 1.0),
        (0.045, 0.072, 0.155, 1.0),
        (0.032, 0.054, 0.118, 1.0),
        0.65,
    );

    // Architectural slab panel ribs on exposed outer edges
    cr.set_source_rgba(0.18, 0.42, 0.85, 0.22);
    cr.set_line_width(1.0);
    for c in [3.0, 6.0, 9.0, 12.0, 15.0] {
        let (ax, ay) = cam.to_screen(c, grid_rows, 0.0);
        let (bx, by) = cam.to_screen(c, grid_rows, -0.42);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        let _ = cr.stroke();
    }
    let mut r_rib = 3.5;
    while r_rib < grid_rows {
        let (ax, ay) = cam.to_screen(18.0, r_rib, 0.0);
        let (bx, by) = cam.to_screen(18.0, r_rib, -0.42);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        let _ = cr.stroke();
        r_rib += 3.5;
    }

    // Glowing neon rim strip along outer front deck edge
    let (e_x, e_y) = cam.to_screen(18.0, 0.0, 0.0);
    let (s_x, s_y) = cam.to_screen(18.0, grid_rows, 0.0);
    let (w_x, w_y) = cam.to_screen(0.0, grid_rows, 0.0);
    cr.move_to(w_x, w_y);
    cr.line_to(s_x, s_y);
    cr.line_to(e_x, e_y);
    cr.set_source_rgba(0.22, 0.78, 1.0, 0.56);
    cr.set_line_width(2.0);
    let _ = cr.stroke();

    // Subtle checker shading + optional floor grid
    if world.show_grid {
        for c in 0..18 {
            for r in 0..max_row_i {
                if (c + r) % 2 == 0 {
                    draw_iso_quad(cr, cam, c as f64, r as f64, (c + 1) as f64, (r + 1) as f64, 0.002);
                    cr.set_source_rgba(0.22, 0.45, 0.85, 0.045);
                    let _ = cr.fill();
                }
            }
        }
        cr.set_line_width(0.75);
        cr.set_source_rgba(0.32, 0.62, 0.98, 0.11);
        for c in 1..18 {
            let (p0x, p0y) = cam.to_screen(c as f64, 0.0, 0.005);
            let (p1x, p1y) = cam.to_screen(c as f64, grid_rows, 0.005);
            cr.move_to(p0x, p0y);
            cr.line_to(p1x, p1y);
            let _ = cr.stroke();
        }
        for r in 1..max_row_i {
            let (p0x, p0y) = cam.to_screen(0.0, r as f64, 0.005);
            let (p1x, p1y) = cam.to_screen(18.0, r as f64, 0.005);
            cr.move_to(p0x, p0y);
            cr.line_to(p1x, p1y);
            let _ = cr.stroke();
        }
    }

    // 1. Manager Office Floor: Dark Navy-Walnut Parquet Plank Floor
    draw_iso_quad(cr, cam, 0.2, 0.2, 6.2, 5.4, 0.01);
    cr.set_source_rgba(0.14, 0.18, 0.34, 0.92);
    let _ = cr.fill_preserve();
    let _ = cr.save();
    cr.clip_preserve();
    cr.set_line_width(0.8);
    for row in 0..14 {
        let py = 0.2 + (row as f64) * 0.38;
        let (a0x, a0y) = cam.to_screen(0.2, py, 0.011);
        let (a1x, a1y) = cam.to_screen(6.2, py, 0.011);
        cr.move_to(a0x, a0y);
        cr.line_to(a1x, a1y);
        cr.set_source_rgba(0.28, 0.42, 0.72, 0.16);
        let _ = cr.stroke();
    }
    // Manager focal rug under desk
    draw_iso_quad(cr, cam, 1.5, 1.3, 4.6, 4.2, 0.013);
    cr.set_source_rgba(0.10, 0.22, 0.46, 0.85);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.22, 0.80, 1.0, 0.35);
    cr.set_line_width(1.1);
    let _ = cr.stroke();
    let _ = cr.restore();
    cr.set_source_rgba(0.24, 0.78, 1.0, 0.42);
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    // 2. Server Room Floor: Raised Anti-Static Grid with Subtle Neon Circuit Traces
    draw_iso_quad(cr, cam, 12.6, 0.2, 17.8, 5.4, 0.015);
    cr.set_source_rgba(0.06, 0.09, 0.21, 0.95);
    let _ = cr.fill_preserve();
    let _ = cr.save();
    cr.clip_preserve();
    cr.set_line_width(0.9);
    cr.set_source_rgba(0.54, 0.36, 1.0, 0.20);
    for gx in [13.4, 14.6, 15.8, 17.0] {
        let (a0x, a0y) = cam.to_screen(gx, 0.2, 0.016);
        let (a1x, a1y) = cam.to_screen(gx, 5.4, 0.016);
        cr.move_to(a0x, a0y);
        cr.line_to(a1x, a1y);
        let _ = cr.stroke();
    }
    for gy in [1.2, 2.4, 3.6, 4.6] {
        let (a0x, a0y) = cam.to_screen(12.6, gy, 0.016);
        let (a1x, a1y) = cam.to_screen(17.8, gy, 0.016);
        cr.move_to(a0x, a0y);
        cr.line_to(a1x, a1y);
        let _ = cr.stroke();
    }
    let _ = cr.restore();
    cr.set_source_rgba(0.60, 0.42, 1.0, 0.48);
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    // 3. Meeting Room Floor: Deep Violet Bordered Conference Rug
    draw_iso_quad(cr, cam, 0.5, 6.4, 5.3, 12.8, 0.012);
    cr.set_source_rgba(0.16, 0.13, 0.34, 0.90);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.62, 0.44, 1.0, 0.42);
    cr.set_line_width(1.3);
    let _ = cr.stroke();
    draw_iso_quad(cr, cam, 0.9, 6.8, 4.9, 12.4, 0.014);
    cr.set_source_rgba(0.45, 0.36, 0.88, 0.25);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    // 4. Relaxation Area Floor: Slate-Teal Lounge Mat + Tile Corner
    draw_iso_quad(cr, cam, 13.1, 6.3, 17.6, 13.2, 0.012);
    cr.set_source_rgba(0.08, 0.16, 0.28, 0.90);
    let _ = cr.fill_preserve();
    let _ = cr.save();
    cr.clip_preserve();
    // Cafe corner tile checks near Water Cooler & Espresso Bar
    for c in 15..18 {
        for r in 6..10 {
            if (c + r) % 2 == 0 {
                draw_iso_quad(cr, cam, c as f64, r as f64, (c + 1) as f64, (r + 1) as f64, 0.013);
                cr.set_source_rgba(0.18, 0.52, 0.68, 0.16);
                let _ = cr.fill();
            }
        }
    }
    let _ = cr.restore();
    cr.set_source_rgba(0.18, 0.84, 0.90, 0.36);
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    // 5. IT Department Plush Concentric Geometric Carpet (scales dynamically for Agents 5+)
    let carpet_y1 = if world.desks.len() > 4 {
        (grid_rows - 1.0).max(12.1)
    } else {
        12.1
    };
    draw_iso_quad(cr, cam, 5.9, 5.5, 12.5, carpet_y1, 0.014);
    cr.set_source_rgba(0.10, 0.18, 0.40, 0.96);
    let _ = cr.fill_preserve();
    let _ = cr.save();
    cr.clip_preserve();
    for gx in [7.1, 9.2, 11.3] {
        let mut gy = 6.8;
        while gy < carpet_y1 - 0.5 {
            let (cx, cy) = cam.to_screen(gx, gy, 0.016);
            let rx = cam.tile_w * 0.74;
            let ry = cam.tile_h * 0.74;
            let _ = cr.save();
            cr.translate(cx, cy);
            cr.scale(1.0, ry / rx.max(1.0));
            cr.arc(0.0, 0.0, rx, 0.0, 2.0 * PI);
            cr.set_source_rgba(0.24, 0.48, 0.92, 0.42);
            let _ = cr.fill();
            cr.arc(0.0, 0.0, rx * 0.62, 0.0, 2.0 * PI);
            cr.set_source_rgba(0.16, 0.82, 1.0, 0.46);
            let _ = cr.fill();
            cr.arc(0.0, 0.0, rx * 0.28, 0.0, 2.0 * PI);
            cr.set_source_rgba(0.76, 0.94, 1.0, 0.56);
            let _ = cr.fill();
            let _ = cr.restore();
            gy += 2.0;
        }
    }
    // Inner stitched border
    draw_iso_quad(cr, cam, 6.1, 5.7, 12.3, carpet_y1 - 0.2, 0.017);
    cr.set_source_rgba(0.24, 0.82, 1.0, 0.25);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
    let _ = cr.restore();
    cr.set_source_rgba(0.24, 0.78, 1.0, 0.48);
    cr.set_line_width(1.4);
    let _ = cr.stroke();

    // Doorway Glowing Threshold Strips
    for (x0, y0, x1, y1, col) in [
        (2.4, 5.38, 4.0, 5.42, (0.22, 0.84, 1.0)),
        (6.18, 3.0, 6.22, 4.4, (0.22, 0.84, 1.0)),
        (12.58, 3.0, 12.62, 4.4, (0.62, 0.44, 1.0)),
    ] {
        draw_iso_quad(cr, cam, x0, y0, x1, y1, 0.018);
        cr.set_source_rgba(col.0, col.1, col.2, 0.55);
        let _ = cr.fill();
    }

    // Record clickable floor zones
    let record_zone = |target: InteractiveTarget, x0: f64, y0: f64, x1: f64, y1: f64, tip: &str, boxes: &mut Vec<HitBox>| {
        let pts = [
            cam.to_screen(x0, y0, 0.0),
            cam.to_screen(x1, y0, 0.0),
            cam.to_screen(x1, y1, 0.0),
            cam.to_screen(x0, y1, 0.0),
        ];
        let min_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        boxes.push(HitBox {
            target,
            min_x,
            min_y,
            max_x,
            max_y,
            depth: 0.1,
            tooltip: tip.into(),
        });
    };
    record_zone(InteractiveTarget::MeetingRoom, 0.5, 6.4, 5.3, 12.8, "Meeting Room • Click to open Agent Messages & A2A Sync", out_boxes);
    record_zone(InteractiveTarget::ServerRoom, 12.6, 0.2, 17.8, 5.4, "Server Room • Click to inspect System Monitor & Host Telemetry", out_boxes);
    record_zone(InteractiveTarget::RelaxationArea, 13.1, 6.3, 17.6, 13.2, "Relaxation Lounge • Idle Agents recharge here", out_boxes);
}

fn draw_back_walls_and_displays(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
) {
    let wall_h = 3.1;
    let grid_rows = world.effective_grid_rows();

    // Thick West Wall (gx = -0.22..0.0, gy = -0.22..grid_rows)
    draw_iso_box(
        cr,
        cam,
        -0.22,
        -0.22,
        0.0,
        grid_rows,
        0.0,
        wall_h,
        (0.15, 0.22, 0.38, 1.0),
        (0.12, 0.18, 0.33, 1.0),
        (0.10, 0.15, 0.28, 1.0),
        0.4,
    );

    // Thick North Wall (gy = -0.22..0.0, gx = 0.0..18.0)
    draw_iso_box(
        cr,
        cam,
        0.0,
        -0.22,
        18.0,
        0.0,
        0.0,
        wall_h,
        (0.13, 0.20, 0.35, 1.0),
        (0.08, 0.12, 0.24, 1.0),
        (0.07, 0.10, 0.20, 1.0),
        0.4,
    );

    // Subtle wall paneling ribs + baseboard + neon ceiling cove line
    for (p0, p1) in [((0.0, grid_rows), (0.0, 0.0)), ((0.0, 0.0), (18.0, 0.0))] {
        let (a0x, a0y) = cam.to_screen(p0.0, p0.1, wall_h - 0.12);
        let (a1x, a1y) = cam.to_screen(p1.0, p1.1, wall_h - 0.12);
        cr.move_to(a0x, a0y);
        cr.line_to(a1x, a1y);
        cr.set_source_rgba(0.24, 0.84, 1.0, 0.62);
        cr.set_line_width(2.2);
        let _ = cr.stroke();

        // Wainscoting chair rail
        let (m0x, m0y) = cam.to_screen(p0.0, p0.1, 0.92);
        let (m1x, m1y) = cam.to_screen(p1.0, p1.1, 0.92);
        cr.move_to(m0x, m0y);
        cr.line_to(m1x, m1y);
        cr.set_source_rgba(0.38, 0.56, 0.92, 0.28);
        cr.set_line_width(1.4);
        let _ = cr.stroke();
    }

    // Architectural pilasters / wall columns with subtle LED strips
    for (cx, cy) in [(0.02, 5.4), (0.02, 13.85), (6.2, 0.02), (12.6, 0.02), (17.85, 0.02)] {
        draw_iso_box(
            cr,
            cam,
            cx - 0.10,
            cy - 0.10,
            cx + 0.10,
            cy + 0.10,
            0.0,
            wall_h + 0.04,
            (0.20, 0.30, 0.52, 1.0),
            (0.14, 0.21, 0.40, 1.0),
            (0.11, 0.17, 0.34, 1.0),
            0.5,
        );
    }

    // Framed Pixel-Art Paintings (nodding to classic isometric office art, rendered in Neo synth palette)
    draw_pixel_painting(cr, cam, 0.03, 1.35, 0.03, 2.45, 1.40, 2.38, true, (0.20, 0.82, 1.0));
    draw_pixel_painting(cr, cam, 0.03, 3.25, 0.03, 4.25, 1.45, 2.35, false, (0.64, 0.44, 1.0));
    draw_pixel_painting(cr, cam, 10.9, 0.03, 12.0, 0.03, 1.55, 2.42, true, (0.24, 0.92, 0.78));

    // Manager Wall Project Management Screen (North wall gx 2.1..5.1)
    {
        let (ax, ay) = cam.to_screen(2.1, 0.05, 2.60);
        let (bx, by) = cam.to_screen(5.1, 0.05, 2.60);
        let (cx, cy) = cam.to_screen(5.1, 0.05, 1.12);
        let (dx, dy) = cam.to_screen(2.1, 0.05, 1.12);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        cr.line_to(cx, cy);
        cr.line_to(dx, dy);
        cr.close_path();
        cr.set_source_rgb(0.04, 0.09, 0.19);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0.22, 0.86, 1.0, 0.88);
        cr.set_line_width(1.9);
        let _ = cr.stroke();

        // Connector beam + 8 live pipeline stage nodes
        let (c0x, c0y) = cam.to_screen(2.40, 0.07, 1.92);
        let (c1x, c1y) = cam.to_screen(4.80, 0.07, 1.92);
        cr.move_to(c0x, c0y);
        cr.line_to(c1x, c1y);
        cr.set_source_rgba(0.24, 0.56, 0.95, 0.45);
        cr.set_line_width(1.8);
        let _ = cr.stroke();

        let stage_idx = world
            .metrics
            .workflow_stage
            .and_then(|st| WorkflowStage::PIPELINE.iter().position(|p| *p == st))
            .unwrap_or(0);
        for i in 0..8 {
            let t = i as f64 / 7.0;
            let gx = 2.40 + 2.40 * t;
            let (px, py) = cam.to_screen(gx, 0.08, 1.92);
            let done = world.metrics.workflow_stage == Some(WorkflowStage::Completed) || i < stage_idx;
            let cur = !world.metrics.workflow_title.is_empty() && i == stage_idx;
            if done {
                cr.set_source_rgb(0.22, 0.96, 0.72);
            } else if cur {
                let pulse = (world.time_sec * 4.5).sin() * 0.5 + 0.5;
                cr.set_source_rgba(0.22, 0.86, 1.0, 0.7 + 0.3 * pulse);
            } else {
                cr.set_source_rgba(0.45, 0.58, 0.86, 0.45);
            }
            cr.arc(px, py, (cam.tile_w * 0.058).max(2.3), 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        // Top header bar + lower telemetry progress bar
        let (lx, ly) = cam.to_screen(2.35, 0.08, 2.34);
        let (rx, ry) = cam.to_screen(4.85, 0.08, 2.34);
        cr.move_to(lx, ly);
        cr.line_to(rx, ry);
        cr.set_source_rgba(0.22, 0.86, 1.0, 0.78);
        cr.set_line_width(2.2);
        let _ = cr.stroke();

        let prog = if world.metrics.task_stats.total > 0 {
            world.metrics.task_stats.completed as f64 / world.metrics.task_stats.total as f64
        } else {
            0.08
        };
        let (p0x, p0y) = cam.to_screen(2.35, 0.08, 1.40);
        let (p1x, p1y) = cam.to_screen(2.35 + 2.50 * prog.clamp(0.08, 1.0), 0.08, 1.40);
        cr.move_to(p0x, p0y);
        cr.line_to(p1x, p1y);
        cr.set_source_rgba(0.26, 0.94, 0.78, 0.86);
        cr.set_line_width(3.0);
        let _ = cr.stroke();
    }

    // Project Planning Kanban Board (North wall gx 6.8..10.2)
    {
        let (ax, ay) = cam.to_screen(6.8, 0.05, 2.68);
        let (bx, by) = cam.to_screen(10.2, 0.05, 2.68);
        let (cx, cy) = cam.to_screen(10.2, 0.05, 1.02);
        let (dx, dy) = cam.to_screen(6.8, 0.05, 1.02);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        cr.line_to(cx, cy);
        cr.line_to(dx, dy);
        cr.close_path();
        cr.set_source_rgb(0.07, 0.13, 0.27);
        let _ = cr.fill_preserve();
        let hov = matches!(world.hovered_target, Some(InteractiveTarget::ProjectBoard));
        cr.set_source_rgba(0.32, 0.86, 1.0, if hov { 1.0 } else { 0.82 });
        cr.set_line_width(if hov { 2.4 } else { 1.7 });
        let _ = cr.stroke();

        // Column header strip + vertical dividers
        let (hx0, hy0) = cam.to_screen(6.95, 0.07, 2.48);
        let (hx1, hy1) = cam.to_screen(10.05, 0.07, 2.48);
        cr.move_to(hx0, hy0);
        cr.line_to(hx1, hy1);
        cr.set_source_rgba(0.24, 0.78, 1.0, 0.55);
        cr.set_line_width(2.0);
        let _ = cr.stroke();
        for div in 1..4 {
            let dgx = 6.95 + (div as f64) * 0.77;
            let (d0x, d0y) = cam.to_screen(dgx, 0.07, 2.45);
            let (d1x, d1y) = cam.to_screen(dgx, 0.07, 1.15);
            cr.move_to(d0x, d0y);
            cr.line_to(d1x, d1y);
            cr.set_source_rgba(0.36, 0.54, 0.90, 0.30);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }

        // 4 columns on Kanban board: Ready | Run | Gate | Done
        let counts = [
            (world.metrics.task_stats.ready, (0.32, 0.72, 1.0)),
            (world.metrics.task_stats.running, (0.20, 0.94, 0.72)),
            (world.metrics.task_stats.awaiting_approval, (1.0, 0.74, 0.24)),
            (world.metrics.task_stats.completed, (0.68, 0.44, 1.0)),
        ];
        for (col_i, (cnt, col)) in counts.iter().enumerate() {
            let base_gx = 7.08 + (col_i as f64) * 0.77;
            let show_n = (*cnt).min(3).max(usize::from(*cnt > 0));
            for row_i in 0..show_n {
                let gz = 2.28 - (row_i as f64) * 0.36;
                let (p0x, p0y) = cam.to_screen(base_gx, 0.08, gz);
                let (p1x, p1y) = cam.to_screen(base_gx + 0.54, 0.08, gz);
                let (p2x, p2y) = cam.to_screen(base_gx + 0.54, 0.08, gz - 0.24);
                let (p3x, p3y) = cam.to_screen(base_gx, 0.08, gz - 0.24);
                cr.move_to(p0x, p0y);
                cr.line_to(p1x, p1y);
                cr.line_to(p2x, p2y);
                cr.line_to(p3x, p3y);
                cr.close_path();
                cr.set_source_rgb(col.0, col.1, col.2);
                let _ = cr.fill();
                // Pin highlight dot
                let (pin_x, pin_y) = cam.to_screen(base_gx + 0.27, 0.09, gz - 0.05);
                cr.arc(pin_x, pin_y, 1.5, 0.0, 2.0 * PI);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.85);
                let _ = cr.fill();
            }
        }
        let min_x = [ax, bx, cx, dx].into_iter().fold(f64::INFINITY, f64::min);
        let max_x = [ax, bx, cx, dx].into_iter().fold(f64::NEG_INFINITY, f64::max);
        let min_y = [ay, by, cy, dy].into_iter().fold(f64::INFINITY, f64::min);
        let max_y = [ay, by, cy, dy].into_iter().fold(f64::NEG_INFINITY, f64::max);
        out_boxes.push(HitBox {
            target: InteractiveTarget::ProjectBoard,
            min_x,
            min_y,
            max_x,
            max_y,
            depth: 2.0,
            tooltip: format!(
                "Project Planning Board • {} total ({} run, {} done) — Click to inspect Project & Milestones",
                world.metrics.task_stats.total,
                world.metrics.task_stats.running,
                world.metrics.task_stats.completed
            ),
        });
    }

    // Meeting Room West Wall Holo Screen with Animated A2A Graph & Bars
    draw_meeting_wall_display(cr, cam, world);
}

#[allow(clippy::too_many_arguments)]
fn draw_pixel_painting(
    cr: &cairo::Context,
    cam: &IsoCamera,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z0: f64,
    z1: f64,
    mountain: bool,
    accent: (f64, f64, f64),
) {
    let (ax, ay) = cam.to_screen(x0, y0, z1);
    let (bx, by) = cam.to_screen(x1, y1, z1);
    let (cx, cy) = cam.to_screen(x1, y1, z0);
    let (dx, dy) = cam.to_screen(x0, y0, z0);
    cr.move_to(ax, ay);
    cr.line_to(bx, by);
    cr.line_to(cx, cy);
    cr.line_to(dx, dy);
    cr.close_path();
    cr.set_source_rgb(0.06, 0.11, 0.24);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.85);
    cr.set_line_width(1.6);
    let _ = cr.stroke();

    // Inner stylized pixel mountain/skyline silhouette
    let mx0 = x0 + (x1 - x0) * 0.15;
    let my0 = y0 + (y1 - y0) * 0.15;
    let mx1 = x0 + (x1 - x0) * 0.85;
    let my1 = y0 + (y1 - y0) * 0.85;
    let mid_x = (x0 + x1) * 0.5;
    let mid_y = (y0 + y1) * 0.5;
    let (p0x, p0y) = cam.to_screen(mx0, my0, z0 + 0.12);
    let (pkx, pky) = cam.to_screen(mid_x, mid_y, z0 + (z1 - z0) * if mountain { 0.74 } else { 0.56 });
    let (p1x, p1y) = cam.to_screen(mx1, my1, z0 + 0.12);
    cr.move_to(p0x, p0y);
    cr.line_to(pkx, pky);
    cr.line_to(p1x, p1y);
    cr.close_path();
    cr.set_source_rgba(accent.0 * 0.65, accent.1 * 0.78, accent.2, 0.78);
    let _ = cr.fill();

    // Glowing moon/sun dot
    let (sx, sy) = cam.to_screen(x0 + (x1 - x0) * 0.72, y0 + (y1 - y0) * 0.72, z0 + (z1 - z0) * 0.76);
    cr.arc(sx, sy, (cam.tile_w * 0.05).max(2.0), 0.0, 2.0 * PI);
    cr.set_source_rgba(0.84, 0.96, 1.0, 0.85);
    let _ = cr.fill();
}

fn draw_meeting_wall_display(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    let (ax, ay) = cam.to_screen(0.04, 7.8, 2.60);
    let (bx, by) = cam.to_screen(0.04, 10.7, 2.60);
    let (cx, cy) = cam.to_screen(0.04, 10.7, 1.12);
    let (dx, dy) = cam.to_screen(0.04, 7.8, 1.12);
    cr.move_to(ax, ay);
    cr.line_to(bx, by);
    cr.line_to(cx, cy);
    cr.line_to(dx, dy);
    cr.close_path();
    cr.set_source_rgb(0.06, 0.09, 0.22);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.64, 0.44, 1.0, 0.84);
    cr.set_line_width(1.7);
    let _ = cr.stroke();

    // Animated telemetry waveform bars + A2A triangle topology
    let active = world.metrics.active_agents > 0 || !world.beams.is_empty();
    for i in 0..5 {
        let gy = 8.2 + (i as f64) * 0.48;
        let amp = if active {
            0.25 + 0.65 * ((world.time_sec * 4.0 + i as f64 * 1.1).sin() * 0.5 + 0.5)
        } else {
            0.18
        };
        let (b0x, b0y) = cam.to_screen(0.07, gy, 1.32);
        let (b1x, b1y) = cam.to_screen(0.07, gy, 1.32 + amp * 0.92);
        cr.move_to(b0x, b0y);
        cr.line_to(b1x, b1y);
        cr.set_source_rgba(0.32, 0.84, 1.0, 0.85);
        cr.set_line_width(3.0);
        let _ = cr.stroke();
    }
}

fn draw_glass_partitions(cr: &cairo::Context, cam: &IsoCamera) {
    let glass_segments = [
        // Manager Office glass walls with doorway openings
        ((6.2, 0.2), (6.2, 3.0)),
        ((6.2, 4.4), (6.2, 5.4)),
        ((0.2, 5.4), (2.4, 5.4)),
        ((4.0, 5.4), (6.2, 5.4)),
        // Server Room glass walls
        ((12.6, 0.2), (12.6, 3.0)),
        ((12.6, 4.4), (12.6, 5.4)),
        ((12.6, 5.4), (17.8, 5.4)),
    ];
    for ((x0, y0), (x1, y1)) in glass_segments {
        let (ax, ay) = cam.to_screen(x0, y0, 1.62);
        let (bx, by) = cam.to_screen(x1, y1, 1.62);
        let (cx, cy) = cam.to_screen(x1, y1, 0.02);
        let (dx, dy) = cam.to_screen(x0, y0, 0.02);
        cr.move_to(ax, ay);
        cr.line_to(bx, by);
        cr.line_to(cx, cy);
        cr.line_to(dx, dy);
        cr.close_path();
        cr.set_source_rgba(0.24, 0.76, 1.0, 0.11);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0.32, 0.84, 1.0, 0.44);
        cr.set_line_width(1.4);
        let _ = cr.stroke();

        // Aluminum architectural mullions at endpoints + specular diagonal sheen
        for (px, py) in [(x0, y0), (x1, y1)] {
            let (m0x, m0y) = cam.to_screen(px, py, 0.02);
            let (m1x, m1y) = cam.to_screen(px, py, 1.66);
            cr.move_to(m0x, m0y);
            cr.line_to(m1x, m1y);
            cr.set_source_rgba(0.45, 0.62, 0.90, 0.65);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
        let mx0 = x0 + (x1 - x0) * 0.30;
        let my0 = y0 + (y1 - y0) * 0.30;
        let mx1 = x0 + (x1 - x0) * 0.65;
        let my1 = y0 + (y1 - y0) * 0.65;
        let (s0x, s0y) = cam.to_screen(mx0, my0, 1.38);
        let (s1x, s1y) = cam.to_screen(mx1, my1, 0.38);
        cr.move_to(s0x, s0y);
        cr.line_to(s1x, s1y);
        cr.set_source_rgba(0.76, 0.95, 1.0, 0.18);
        cr.set_line_width(2.5);
        let _ = cr.stroke();
    }
}

fn draw_executive_desk(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
    gx: f64,
    gy: f64,
) {
    draw_shadow_ellipse(cr, cam, gx, gy, 1.85, 1.55, 0.36);
    draw_swivel_chair(cr, cam, gx - 1.05, gy, (0.16, 0.84, 1.0), true);

    let hov = matches!(world.hovered_target, Some(InteractiveTarget::ManagerDesk));
    let sel = matches!(world.selected_target, Some(InteractiveTarget::ManagerDesk));
    let outline = if sel || hov { 0.98 } else { 0.58 };

    // Recessed under-desk pedestal drawer cabinets
    draw_iso_box(
        cr,
        cam,
        gx - 0.55,
        gy - 1.00,
        gx + 0.45,
        gy - 0.52,
        0.0,
        0.66,
        (0.10, 0.15, 0.29, 1.0),
        (0.08, 0.12, 0.24, 1.0),
        (0.06, 0.10, 0.20, 1.0),
        outline,
    );
    draw_iso_box(
        cr,
        cam,
        gx - 0.55,
        gy + 0.48,
        gx + 0.45,
        gy + 0.98,
        0.0,
        0.66,
        (0.10, 0.15, 0.29, 1.0),
        (0.08, 0.12, 0.24, 1.0),
        (0.06, 0.10, 0.20, 1.0),
        outline,
    );

    // Bevelled L-desk main overhang slab
    draw_iso_box(
        cr,
        cam,
        gx - 0.68,
        gy - 1.12,
        gx + 0.58,
        gy + 1.08,
        0.66,
        0.78,
        (0.16, 0.24, 0.44, 1.0),
        (0.11, 0.17, 0.34, 1.0),
        (0.08, 0.13, 0.26, 1.0),
        outline,
    );
    // Side executive wing
    draw_iso_box(
        cr,
        cam,
        gx - 1.25,
        gy + 0.35,
        gx - 0.65,
        gy + 1.08,
        0.0,
        0.75,
        (0.14, 0.21, 0.40, 1.0),
        (0.09, 0.14, 0.28, 1.0),
        (0.07, 0.11, 0.23, 1.0),
        outline,
    );

    // Neon cyan executive desk LED rim
    let (e0x, e0y) = cam.to_screen(gx + 0.58, gy - 1.12, 0.72);
    let (e1x, e1y) = cam.to_screen(gx + 0.58, gy + 1.08, 0.72);
    cr.move_to(e0x, e0y);
    cr.line_to(e1x, e1y);
    cr.set_source_rgba(0.22, 0.88, 1.0, 0.78);
    cr.set_line_width(2.0);
    let _ = cr.stroke();

    // Desk leather mat + keyboard + gold nameplate + coffee mug
    draw_iso_quad(cr, cam, gx - 0.45, gy - 0.42, gx - 0.02, gy + 0.42, 0.785);
    cr.set_source_rgba(0.08, 0.12, 0.22, 0.92);
    let _ = cr.fill();
    draw_iso_box(
        cr,
        cam,
        gx + 0.25,
        gy - 0.92,
        gx + 0.42,
        gy - 0.58,
        0.78,
        0.88,
        (0.96, 0.78, 0.24, 1.0),
        (0.76, 0.58, 0.16, 1.0),
        (0.62, 0.46, 0.12, 1.0),
        0.4,
    );

    // Triple Monitors on Manager Desk
    for off in [-0.64, 0.0, 0.64] {
        draw_monitor(cr, cam, gx + 0.24, gy + off, 0.78, AgentStatus::Running, (0.18, 0.86, 1.0), world.time_sec + off);
    }

    let (sx, sy) = cam.to_screen(gx, gy, 0.6);
    let r = cam.tile_w * 0.98;
    out_boxes.push(HitBox {
        target: InteractiveTarget::ManagerDesk,
        min_x: sx - r,
        min_y: sy - r * 0.92,
        max_x: sx + r,
        max_y: sy + r * 0.62,
        depth: gx + gy + 0.3,
        tooltip: "Manager Office • Click to open Manager Briefing, Approvals & Team Prompt".into(),
    });
}

fn draw_approval_podium(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
    gx: f64,
    gy: f64,
) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.95, 0.95, 0.32);
    let pending = world.metrics.pending_gates;
    let pulse = (world.time_sec * 3.8).sin() * 0.5 + 0.5;
    let top_col = if pending > 0 {
        (0.38, 0.27, 0.14, 1.0)
    } else {
        (0.15, 0.24, 0.45, 1.0)
    };
    // Lower pedestal plinth
    draw_iso_box(
        cr,
        cam,
        gx - 0.48,
        gy - 0.48,
        gx + 0.48,
        gy + 0.48,
        0.0,
        0.22,
        (0.11, 0.16, 0.32, 1.0),
        (0.08, 0.12, 0.24, 1.0),
        (0.06, 0.09, 0.20, 1.0),
        0.55,
    );
    // Main column
    draw_iso_box(
        cr,
        cam,
        gx - 0.36,
        gy - 0.36,
        gx + 0.36,
        gy + 0.36,
        0.22,
        0.95,
        top_col,
        (0.10, 0.15, 0.30, 1.0),
        (0.07, 0.12, 0.24, 1.0),
        0.70,
    );

    // Holographic scanner beam + floating crystal diamond
    let (cx, cy) = cam.to_screen(gx, gy, 1.06);
    if pending > 0 {
        cr.arc(cx, cy, (cam.tile_w * 0.24) * (1.0 + 0.14 * pulse), 0.0, 2.0 * PI);
        cr.set_source_rgba(1.0, 0.72, 0.18, 0.38 + 0.38 * pulse);
        let _ = cr.fill();
        draw_badge_pill(cr, cx, cy - cam.tile_h * 0.90, &format!("! {pending} GATE"), (1.0, 0.68, 0.18));
    } else {
        cr.arc(cx, cy, cam.tile_w * 0.16, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.22, 0.88, 1.0, 0.48);
        let _ = cr.fill();
    }

    let r = cam.tile_w * 0.58;
    out_boxes.push(HitBox {
        target: InteractiveTarget::ApprovalArea,
        min_x: cx - r,
        min_y: cy - r * 1.4,
        max_x: cx + r,
        max_y: cy + r * 0.6,
        depth: gx + gy + 0.2,
        tooltip: format!("Decision & Approval Station • {pending} pending gate(s)"),
    });
}

fn draw_task_kiosk(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
    gx: f64,
    gy: f64,
) {
    draw_shadow_ellipse(cr, cam, gx, gy, 1.25, 0.95, 0.30);
    draw_iso_box(
        cr,
        cam,
        gx - 0.68,
        gy - 0.40,
        gx + 0.68,
        gy + 0.40,
        0.0,
        0.74,
        (0.14, 0.24, 0.44, 1.0),
        (0.09, 0.15, 0.31, 1.0),
        (0.07, 0.12, 0.25, 1.0),
        0.58,
    );
    let st = if world.metrics.task_stats.running > 0 { AgentStatus::Running } else { AgentStatus::Idle };
    draw_monitor(cr, cam, gx - 0.24, gy, 0.74, st, (0.58, 0.42, 1.0), world.time_sec);
    draw_monitor(cr, cam, gx + 0.26, gy, 0.74, AgentStatus::Running, (0.22, 0.84, 1.0), world.time_sec + 1.2);

    let (cx, cy) = cam.to_screen(gx, gy, 0.65);
    let r = cam.tile_w * 0.75;
    out_boxes.push(HitBox {
        target: InteractiveTarget::TaskKiosk,
        min_x: cx - r,
        min_y: cy - r,
        max_x: cx + r,
        max_y: cy + r * 0.6,
        depth: gx + gy + 0.2,
        tooltip: format!(
            "Task Management Area • {} Ready / {} Running / {} Done — Click to manage Tasks",
            world.metrics.task_stats.ready,
            world.metrics.task_stats.running,
            world.metrics.task_stats.completed
        ),
    });
}

fn draw_storage_unit(
    cr: &cairo::Context,
    cam: &IsoCamera,
    out_boxes: &mut Vec<HitBox>,
    gx: f64,
    gy: f64,
) {
    draw_shadow_ellipse(cr, cam, gx, gy, 1.55, 0.92, 0.30);
    // Cyan filing cabinet
    draw_iso_box(
        cr,
        cam,
        gx - 0.72,
        gy - 0.36,
        gx - 0.04,
        gy + 0.36,
        0.0,
        0.98,
        (0.18, 0.60, 0.88, 1.0),
        (0.13, 0.46, 0.72, 1.0),
        (0.09, 0.36, 0.58, 1.0),
        0.58,
    );
    // Printer/Scanner on top with paper stack
    draw_iso_box(
        cr,
        cam,
        gx - 0.60,
        gy - 0.24,
        gx - 0.14,
        gy + 0.24,
        0.98,
        1.34,
        (0.78, 0.86, 0.98, 1.0),
        (0.58, 0.68, 0.84, 1.0),
        (0.44, 0.52, 0.70, 1.0),
        0.48,
    );
    draw_iso_box(
        cr,
        cam,
        gx - 0.50,
        gy + 0.10,
        gx - 0.24,
        gy + 0.22,
        1.34,
        1.48,
        (0.92, 0.96, 1.0, 1.0),
        (0.80, 0.86, 0.94, 1.0),
        (0.72, 0.78, 0.88, 1.0),
        0.35,
    );
    // Indigo supply cabinet + metallic drawer pulls
    draw_iso_box(
        cr,
        cam,
        gx + 0.04,
        gy - 0.36,
        gx + 0.74,
        gy + 0.36,
        0.0,
        0.98,
        (0.28, 0.36, 0.72, 1.0),
        (0.20, 0.26, 0.56, 1.0),
        (0.16, 0.21, 0.46, 1.0),
        0.58,
    );
    for gz in [0.32, 0.68] {
        for bx in [gx - 0.38, gx + 0.38] {
            let (h0x, h0y) = cam.to_screen(bx - 0.12, gy + 0.37, gz);
            let (h1x, h1y) = cam.to_screen(bx + 0.12, gy + 0.37, gz);
            cr.move_to(h0x, h0y);
            cr.line_to(h1x, h1y);
            cr.set_source_rgba(0.82, 0.92, 1.0, 0.75);
            cr.set_line_width(1.6);
            let _ = cr.stroke();
        }
    }
    // Glowing telemetry status strip on Shared Data printer
    let (px, py) = cam.to_screen(gx - 0.24, gy + 0.25, 1.18);
    cr.arc(px, py, 2.1, 0.0, 2.0 * PI);
    cr.set_source_rgba(0.24, 0.96, 0.78, 0.95);
    let _ = cr.fill();

    let (cx, cy) = cam.to_screen(gx, gy, 0.65);
    let r = cam.tile_w * 0.80;
    out_boxes.push(HitBox {
        target: InteractiveTarget::StorageEquipment,
        min_x: cx - r,
        min_y: cy - r,
        max_x: cx + r,
        max_y: cy + r * 0.5,
        depth: gx + gy + 0.2,
        tooltip: "Storage & Equipment • Click to inspect Logs, Exports & Account Slots".into(),
    });
}

fn draw_bookshelf(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64, along_y: bool) {
    let (dx, dy) = if along_y { (0.30, 0.70) } else { (0.70, 0.30) };
    draw_shadow_ellipse(cr, cam, gx, gy, dx * 2.1, dy * 2.1, 0.26);
    draw_iso_box(
        cr,
        cam,
        gx - dx,
        gy - dy,
        gx + dx,
        gy + dy,
        0.0,
        1.78,
        (0.19, 0.28, 0.50, 1.0),
        (0.12, 0.18, 0.36, 1.0),
        (0.09, 0.14, 0.29, 1.0),
        0.55,
    );
    let colors = [
        (0.22, 0.84, 1.0),
        (0.62, 0.42, 1.0),
        (0.24, 0.92, 0.74),
        (0.32, 0.56, 1.0),
        (0.96, 0.72, 0.28),
    ];
    for shelf_z in [0.40, 0.88, 1.36] {
        for b in 0..5 {
            let offset = -0.46 + (b as f64) * 0.22;
            let bh = if b % 2 == 0 { 10.0 } else { 8.0 };
            let (bx, by) = if along_y {
                cam.to_screen(gx + 0.24, gy + offset, shelf_z)
            } else {
                cam.to_screen(gx + offset, gy + 0.24, shelf_z)
            };
            let c = colors[(b + (shelf_z * 10.0) as usize) % colors.len()];
            cr.set_source_rgb(c.0, c.1, c.2);
            cr.rectangle(bx - 2.2, by - bh * 0.55, 4.4, bh);
            let _ = cr.fill();
        }
    }
    // Glowing mini holo cube on top shelf
    let (hx, hy) = cam.to_screen(gx, gy, 1.88);
    cr.set_source_rgba(0.24, 0.92, 1.0, 0.78);
    cr.rectangle(hx - 3.0, hy - 3.0, 6.0, 6.0);
    let _ = cr.fill();
}

fn draw_plant(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64, scale: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.46 * scale, 0.46 * scale, 0.30);
    // Ceramic pot + darker soil rim
    draw_iso_box(
        cr,
        cam,
        gx - 0.19 * scale,
        gy - 0.19 * scale,
        gx + 0.19 * scale,
        gy + 0.19 * scale,
        0.0,
        0.42 * scale,
        (0.10, 0.16, 0.26, 1.0),
        (0.18, 0.26, 0.48, 1.0),
        (0.14, 0.20, 0.38, 1.0),
        0.45,
    );
    // Lush layered pixel leaf clusters
    let (cx, cy) = cam.to_screen(gx, gy, 0.58 * scale);
    let r = cam.tile_w * 0.19 * scale;
    for (ox, oy, sz, col) in [
        (-r * 0.62, r * 0.05, 0.68, (0.07, 0.52, 0.50)),
        (r * 0.62, r * 0.05, 0.68, (0.09, 0.62, 0.58)),
        (0.0, r * 0.28, 0.72, (0.10, 0.68, 0.62)),
        (-r * 0.30, -r * 0.42, 0.62, (0.12, 0.76, 0.68)),
        (r * 0.30, -r * 0.42, 0.62, (0.14, 0.80, 0.72)),
        (0.0, -r * 0.18, 0.74, (0.16, 0.86, 0.76)),
    ] {
        cr.arc(cx + ox, cy + oy, r * sz, 0.0, 2.0 * PI);
        cr.set_source_rgb(col.0, col.1, col.2);
        let _ = cr.fill();
    }
}

fn draw_server_rack(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64, rack_idx: usize) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.80, 0.80, 0.36);
    draw_iso_box(
        cr,
        cam,
        gx - 0.39,
        gy - 0.39,
        gx + 0.39,
        gy + 0.39,
        0.0,
        2.12,
        (0.13, 0.18, 0.34, 1.0),
        (0.07, 0.10, 0.22, 1.0),
        (0.06, 0.08, 0.18, 1.0),
        0.68,
    );
    // Horizontal rack blade slats & CPU/RAM LED telemetry
    let load = (world.metrics.cpu_percent as f64 / 100.0).clamp(0.18, 1.0);
    for row in 0..6 {
        let gz = 0.28 + (row as f64) * 0.30;
        let (sl0x, sl0y) = cam.to_screen(gx - 0.24, gy + 0.40, gz);
        let (sl1x, sl1y) = cam.to_screen(gx + 0.24, gy + 0.40, gz);
        cr.move_to(sl0x, sl0y);
        cr.line_to(sl1x, sl1y);
        cr.set_source_rgba(0.16, 0.24, 0.45, 0.55);
        cr.set_line_width(1.6);
        let _ = cr.stroke();

        let blink = ((world.time_sec * (3.2 + rack_idx as f64 * 0.9) + row as f64).sin() * 0.5 + 0.5) > (0.62 - load * 0.42);
        let (lx, ly) = cam.to_screen(gx + 0.20, gy + 0.41, gz + 0.04);
        if blink {
            if (rack_idx + row).is_multiple_of(2) {
                cr.set_source_rgba(0.18, 0.90, 1.0, 0.96);
            } else {
                cr.set_source_rgba(0.68, 0.42, 1.0, 0.96);
            }
        } else {
            cr.set_source_rgba(0.22, 0.32, 0.56, 0.42);
        }
        cr.arc(lx, ly, (cam.tile_w * 0.042).max(1.8), 0.0, 2.0 * PI);
        let _ = cr.fill();
    }
    if world.metrics.unlocked_upgrades.contains("quantum_cooling") {
        let (rx, ry) = cam.to_screen(gx, gy, 2.18);
        let pulse = (world.time_sec * 3.5 + rack_idx as f64).sin() * 0.5 + 0.5;
        cr.arc(rx, ry, cam.tile_w * 0.30, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.20, 0.94, 1.0, 0.40 + 0.48 * pulse);
        cr.set_line_width(2.2);
        let _ = cr.stroke();
    }
}

fn draw_server_cable_trays(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    // 1. Visual Shared Data Bus floor fiber traces linking Manager -> Vault Hub -> Server Room & Agent Desks
    let _ = cr.save();
    let bus_alpha = 0.28 + 0.14 * (world.time_sec * 1.8).sin().abs();
    cr.set_source_rgba(0.18, 0.84, 0.98, bus_alpha);
    cr.set_line_width(2.0);
    cr.set_dash(&[6.0, 4.0], -(world.time_sec * 16.0));
    let (mx, my) = cam.to_screen(3.3, 2.7, 0.04);
    let (hx, hy) = cam.to_screen(11.1, 1.5, 0.04);
    let (sx, sy) = cam.to_screen(13.7, 1.45, 0.04);
    let (cx, cy) = cam.to_screen(9.2, 4.6, 0.04);
    cr.move_to(mx, my);
    cr.line_to(hx, hy);
    cr.line_to(sx, sy);
    let _ = cr.stroke();

    cr.move_to(hx, hy);
    cr.line_to(cx, cy);
    for d in &world.desks {
        let (dx, dy) = cam.to_screen(d.desk_gx, d.desk_gy, 0.04);
        cr.move_to(cx, cy);
        cr.line_to(dx, cy);
        cr.line_to(dx, dy);
    }
    let _ = cr.stroke();
    cr.set_dash(&[], 0.0);

    // Subtle Shared Vault Hub node ring on top of storage/vault unit
    let (vx, vy) = cam.to_screen(11.1, 1.5, 1.18);
    cr.arc(vx, vy, (cam.tile_w * 0.12).max(4.0), 0.0, 2.0 * PI);
    cr.set_source_rgba(0.18, 0.88, 1.0, 0.48);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.70, 0.96, 1.0, 0.85);
    cr.set_line_width(1.2);
    let _ = cr.stroke();
    let _ = cr.restore();

    // 2. Overhead illuminated neon cable tray connecting the 3 back racks to the side rack
    let (a0x, a0y) = cam.to_screen(13.7, 1.45, 2.22);
    let (a1x, a1y) = cam.to_screen(16.4, 1.45, 2.22);
    let (a2x, a2y) = cam.to_screen(16.4, 3.4, 2.22);
    cr.move_to(a0x, a0y);
    cr.line_to(a1x, a1y);
    cr.line_to(a2x, a2y);
    let pulse = (world.time_sec * 2.2).sin() * 0.5 + 0.5;
    cr.set_source_rgba(0.45, 0.36, 1.0, 0.35 + 0.25 * pulse);
    cr.set_line_width(3.0);
    let _ = cr.stroke();
}

fn draw_meeting_table(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64) {
    for (cx, cy) in [
        (gx - 1.12, gy - 0.35),
        (gx + 1.12, gy - 0.35),
        (gx - 1.12, gy + 0.52),
        (gx + 1.12, gy + 0.52),
    ] {
        draw_swivel_chair(cr, cam, cx, cy, (0.58, 0.42, 1.0), false);
    }

    draw_shadow_ellipse(cr, cam, gx, gy, 1.65, 1.95, 0.34);
    draw_iso_box(
        cr,
        cam,
        gx - 0.74,
        gy - 1.08,
        gx + 0.74,
        gy + 1.08,
        0.0,
        0.70,
        (0.18, 0.25, 0.50, 0.96),
        (0.11, 0.16, 0.35, 1.0),
        (0.09, 0.13, 0.29, 1.0),
        0.62,
    );
    // Illuminated inlay glass center runner
    draw_iso_quad(cr, cam, gx - 0.30, gy - 0.66, gx + 0.30, gy + 0.66, 0.706);
    cr.set_source_rgba(0.12, 0.44, 0.78, 0.62);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.32, 0.84, 1.0, 0.65);
    cr.set_line_width(1.1);
    let _ = cr.stroke();

    // Small data tablets near 2 seats
    for (tx, ty) in [(gx - 0.52, gy - 0.32), (gx + 0.48, gy + 0.46)] {
        draw_iso_quad(cr, cam, tx - 0.10, ty - 0.14, tx + 0.10, ty + 0.14, 0.71);
        cr.set_source_rgba(0.28, 0.86, 1.0, 0.75);
        let _ = cr.fill();
    }

    // Central Holographic A2A Orb (+ orbital diamond upgrade if unlocked)
    let (hx, hy) = cam.to_screen(gx, gy, 0.90);
    let pulse = (world.time_sec * 2.5).sin() * 0.5 + 0.5;
    cr.arc(hx, hy, cam.tile_w * (0.15 + 0.03 * pulse), 0.0, 2.0 * PI);
    cr.set_source_rgba(0.45, 0.68, 1.0, 0.50 + 0.32 * pulse);
    let _ = cr.fill();
    if world.metrics.unlocked_upgrades.contains("holo_meeting_core") {
        let (tx, ty) = cam.to_screen(gx, gy, 1.32 + 0.09 * pulse);
        cr.move_to(tx, ty - 11.0);
        cr.line_to(tx + 9.5, ty);
        cr.line_to(tx, ty + 11.0);
        cr.line_to(tx - 9.5, ty);
        cr.close_path();
        cr.set_source_rgba(0.22, 0.94, 1.0, 0.86);
        let _ = cr.fill();
        cr.arc(tx, ty, 14.0 + 2.0 * pulse, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.62, 0.44, 1.0, 0.48);
        cr.set_line_width(1.3);
        let _ = cr.stroke();
    }
}

fn draw_water_cooler(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.58, 0.58, 0.30);
    draw_iso_box(
        cr,
        cam,
        gx - 0.25,
        gy - 0.25,
        gx + 0.25,
        gy + 0.25,
        0.0,
        0.92,
        (0.76, 0.84, 0.96, 1.0),
        (0.56, 0.66, 0.82, 1.0),
        (0.44, 0.54, 0.70, 1.0),
        0.48,
    );
    // Red & Blue dispenser taps on front face
    let (rtx, rty) = cam.to_screen(gx + 0.14, gy + 0.26, 0.74);
    cr.set_source_rgb(0.95, 0.35, 0.35);
    cr.rectangle(rtx - 2.0, rty - 2.0, 3.5, 4.0);
    let _ = cr.fill();
    let (btx, bty) = cam.to_screen(gx - 0.06, gy + 0.26, 0.74);
    cr.set_source_rgb(0.22, 0.76, 1.0);
    cr.rectangle(btx - 2.0, bty - 2.0, 3.5, 4.0);
    let _ = cr.fill();

    // Translucent cyan water jug
    draw_iso_box(
        cr,
        cam,
        gx - 0.18,
        gy - 0.18,
        gx + 0.18,
        gy + 0.18,
        0.92,
        1.50,
        (0.34, 0.90, 1.0, 0.84),
        (0.16, 0.74, 0.96, 0.76),
        (0.12, 0.58, 0.86, 0.76),
        0.52,
    );
    let b_z = 1.02 + ((world.time_sec * 0.8) % 0.42);
    let (bx, by) = cam.to_screen(gx, gy, b_z);
    cr.arc(bx, by, 2.2, 0.0, 2.0 * PI);
    cr.set_source_rgba(0.88, 0.98, 1.0, 0.88);
    let _ = cr.fill();
}

fn draw_coffee_bar(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.95, 0.85, 0.30);
    draw_iso_box(
        cr,
        cam,
        gx - 0.40,
        gy - 0.56,
        gx + 0.40,
        gy + 0.56,
        0.0,
        0.84,
        (0.17, 0.25, 0.46, 1.0),
        (0.10, 0.16, 0.32, 1.0),
        (0.08, 0.13, 0.26, 1.0),
        0.52,
    );
    // Espresso machine + stacked mugs
    draw_iso_box(
        cr,
        cam,
        gx - 0.18,
        gy - 0.22,
        gx + 0.18,
        gy + 0.18,
        0.84,
        1.30,
        (0.32, 0.40, 0.62, 1.0),
        (0.20, 0.25, 0.42, 1.0),
        (0.15, 0.19, 0.34, 1.0),
        0.52,
    );
    draw_iso_box(
        cr,
        cam,
        gx - 0.14,
        gy + 0.28,
        gx + 0.02,
        gy + 0.44,
        0.84,
        1.02,
        (0.86, 0.92, 0.98, 1.0),
        (0.68, 0.76, 0.86, 1.0),
        (0.56, 0.64, 0.76, 1.0),
        0.4,
    );
    // Steam wisps
    for off in [0.0, 0.45] {
        let phase = (world.time_sec * 1.4 + off) % 1.0;
        let (sx, sy) = cam.to_screen(gx - 0.04, gy + 0.34, 1.06 + phase * 0.48);
        cr.arc(sx + (phase * 4.5).sin() * 2.2, sy, 2.6, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.84, 0.96, 1.0, (1.0 - phase) * 0.56);
        let _ = cr.fill();
    }
}

fn draw_lounge_sofa(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 1.35, 1.45, 0.32);
    // Sofa base seat + armrests
    draw_iso_box(
        cr,
        cam,
        gx - 0.50,
        gy - 0.86,
        gx + 0.50,
        gy + 0.86,
        0.0,
        0.46,
        (0.28, 0.33, 0.72, 1.0),
        (0.18, 0.22, 0.54, 1.0),
        (0.14, 0.18, 0.44, 1.0),
        0.52,
    );
    draw_iso_box(
        cr,
        cam,
        gx + 0.20,
        gy - 0.86,
        gx + 0.50,
        gy + 0.86,
        0.46,
        0.96,
        (0.34, 0.38, 0.82, 1.0),
        (0.22, 0.26, 0.62, 1.0),
        (0.18, 0.20, 0.52, 1.0),
        0.52,
    );
    // Cyan accent throw cushion
    draw_iso_box(
        cr,
        cam,
        gx - 0.10,
        gy + 0.44,
        gx + 0.18,
        gy + 0.72,
        0.46,
        0.68,
        (0.22, 0.84, 1.0, 1.0),
        (0.16, 0.64, 0.84, 1.0),
        (0.14, 0.52, 0.72, 1.0),
        0.45,
    );
}

fn draw_lounge_coffee_table(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.68, 0.82, 0.24);
    draw_iso_box(
        cr,
        cam,
        gx - 0.28,
        gy - 0.40,
        gx + 0.28,
        gy + 0.40,
        0.0,
        0.34,
        (0.20, 0.48, 0.78, 0.82),
        (0.12, 0.22, 0.42, 0.90),
        (0.10, 0.18, 0.34, 0.90),
        0.52,
    );
}

fn draw_arcade_cabinet(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.70, 0.70, 0.34);
    draw_iso_box(
        cr,
        cam,
        gx - 0.32,
        gy - 0.32,
        gx + 0.32,
        gy + 0.32,
        0.0,
        1.62,
        (0.38, 0.25, 0.82, 1.0),
        (0.20, 0.14, 0.54, 1.0),
        (0.15, 0.10, 0.42, 1.0),
        0.78,
    );
    let pulse = (world.time_sec * 4.2).sin() * 0.5 + 0.5;
    let (sx, sy) = cam.to_screen(gx + 0.33, gy, 1.08);
    cr.rectangle(sx - 6.0, sy - 7.0, 12.0, 10.0);
    cr.set_source_rgba(0.18, 0.92, 1.0, 0.72 + 0.25 * pulse);
    let _ = cr.fill();
    // Moving retro pixel blip on arcade screen
    let (bx, by) = cam.to_screen(gx + 0.34, gy + (world.time_sec * 3.0).sin() * 0.14, 1.08);
    cr.set_source_rgb(0.98, 0.86, 0.24);
    cr.rectangle(bx - 1.5, by - 1.5, 3.0, 3.0);
    let _ = cr.fill();
}

fn draw_trophy_pedestal(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld, gx: f64, gy: f64) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.54, 0.54, 0.30);
    draw_iso_box(
        cr,
        cam,
        gx - 0.25,
        gy - 0.25,
        gx + 0.25,
        gy + 0.25,
        0.0,
        0.82,
        (0.20, 0.30, 0.56, 1.0),
        (0.12, 0.18, 0.40, 1.0),
        (0.09, 0.14, 0.32, 1.0),
        0.65,
    );
    let (tx, ty) = cam.to_screen(gx, gy, 1.12);
    let pulse = (world.time_sec * 3.2).sin() * 0.5 + 0.5;
    cr.arc(tx, ty, cam.tile_w * 0.15, 0.0, 2.0 * PI);
    cr.set_source_rgba(1.0, 0.84, 0.28, 0.88 + 0.12 * pulse);
    let _ = cr.fill();
    // Crown gleam highlight
    cr.arc(tx - 2.0, ty - 2.0, 2.5, 0.0, 2.0 * PI);
    cr.set_source_rgba(1.0, 0.98, 0.85, 0.9);
    let _ = cr.fill();
}

fn draw_swivel_chair(cr: &cairo::Context, cam: &IsoCamera, gx: f64, gy: f64, accent: (f64, f64, f64), occupied: bool) {
    draw_shadow_ellipse(cr, cam, gx, gy, 0.48, 0.48, 0.28);
    // Chair base post + five-star cross
    let (b0x, b0y) = cam.to_screen(gx, gy, 0.04);
    let (b1x, b1y) = cam.to_screen(gx, gy, 0.22);
    cr.move_to(b0x, b0y);
    cr.line_to(b1x, b1y);
    cr.set_source_rgb(0.22, 0.30, 0.48);
    cr.set_line_width(2.2);
    let _ = cr.stroke();

    draw_iso_box(
        cr,
        cam,
        gx - 0.25,
        gy - 0.25,
        gx + 0.25,
        gy + 0.25,
        0.22,
        0.44,
        (0.18, 0.28, 0.54, 1.0),
        (0.11, 0.18, 0.40, 1.0),
        (0.09, 0.14, 0.34, 1.0),
        0.52,
    );
    if !occupied {
        draw_iso_box(
            cr,
            cam,
            gx - 0.25,
            gy - 0.23,
            gx - 0.13,
            gy + 0.23,
            0.44,
            0.92,
            (accent.0 * 0.75, accent.1 * 0.75, accent.2 * 0.85, 1.0),
            (0.12, 0.20, 0.44, 1.0),
            (0.10, 0.16, 0.36, 1.0),
            0.52,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_monitor(
    cr: &cairo::Context,
    cam: &IsoCamera,
    gx: f64,
    gy: f64,
    base_z: f64,
    status: AgentStatus,
    accent: (f64, f64, f64),
    time_sec: f64,
) {
    let active = status == AgentStatus::Running;
    let is_error = matches!(status, AgentStatus::AuthError | AgentStatus::Error);
    let (ax, ay) = cam.to_screen(gx, gy - 0.32, base_z + 0.64);
    let (bx, by) = cam.to_screen(gx, gy + 0.32, base_z + 0.64);
    let (cx, cy) = cam.to_screen(gx, gy + 0.32, base_z + 0.12);
    let (dx, dy) = cam.to_screen(gx, gy - 0.32, base_z + 0.12);

    let (s0x, s0y) = cam.to_screen(gx, gy, base_z);
    let (s1x, s1y) = cam.to_screen(gx, gy, base_z + 0.18);
    cr.move_to(s0x, s0y);
    cr.line_to(s1x, s1y);
    cr.set_source_rgb(0.26, 0.34, 0.54);
    cr.set_line_width(2.6);
    let _ = cr.stroke();

    cr.move_to(ax, ay);
    cr.line_to(bx, by);
    cr.line_to(cx, cy);
    cr.line_to(dx, dy);
    cr.close_path();
    if is_error {
        cr.set_source_rgba(0.45, 0.10, 0.16, 0.96);
    } else if active {
        cr.set_source_rgba(accent.0 * 0.36, accent.1 * 0.48, accent.2 * 0.68, 0.97);
    } else if status == AgentStatus::Stopped {
        cr.set_source_rgb(0.03, 0.05, 0.11);
    } else {
        cr.set_source_rgb(0.07, 0.12, 0.24);
    }
    let _ = cr.fill_preserve();
    cr.set_source_rgba(
        if is_error { 1.0 } else { accent.0 },
        if is_error { 0.35 } else { accent.1 },
        if is_error { 0.38 } else { accent.2 },
        if active || is_error { 0.98 } else if status == AgentStatus::Stopped { 0.25 } else { 0.55 },
    );
    cr.set_line_width(1.5);
    let _ = cr.stroke();

    if active {
        for i in 0..3 {
            let z = base_z + 0.22 + (i as f64) * 0.13;
            let len = 0.22 + 0.24 * ((time_sec * 3.8 + i as f64 * 1.4).sin() * 0.5 + 0.5);
            let (l0x, l0y) = cam.to_screen(gx - 0.01, gy - 0.22, z);
            let (l1x, l1y) = cam.to_screen(gx - 0.01, gy - 0.22 + len, z);
            cr.move_to(l0x, l0y);
            cr.line_to(l1x, l1y);
            cr.set_source_rgba(0.66, 0.96, 1.0, 0.92);
            cr.set_line_width(1.7);
            let _ = cr.stroke();
        }
    } else if is_error {
        let (ex, ey) = cam.to_screen(gx - 0.01, gy, base_z + 0.38);
        cr.arc(ex, ey, 3.2, 0.0, 2.0 * PI);
        cr.set_source_rgba(1.0, 0.36, 0.36, 0.95);
        let _ = cr.fill();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_agent_workstation(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    out_boxes: &mut Vec<HitBox>,
    desk: &DeskSlot,
    status: AgentStatus,
    hovered: bool,
    selected: bool,
) {
    let gx = desk.desk_gx;
    let gy = desk.desk_gy;
    let active = status == AgentStatus::Running;

    if hovered || selected {
        let (hx, hy) = cam.to_screen(gx - 0.2, gy, 0.02);
        let rx = cam.tile_w * 0.98;
        let ry = cam.tile_h * 0.98;
        let _ = cr.save();
        cr.translate(hx, hy);
        cr.scale(1.0, ry / rx.max(1.0));
        cr.arc(0.0, 0.0, rx, 0.0, 2.0 * PI);
        cr.set_source_rgba(desk.accent.0, desk.accent.1, desk.accent.2, if selected { 0.30 } else { 0.18 });
        let _ = cr.fill_preserve();
        cr.set_source_rgba(desk.accent.0, desk.accent.1, desk.accent.2, 0.88);
        cr.set_line_width(2.0);
        let _ = cr.stroke();
        let _ = cr.restore();
    }

    draw_shadow_ellipse(cr, cam, gx, gy, 1.20, 1.40, 0.35);

    // Side drawer pedestal + under-desk mini workstation PC tower
    draw_iso_box(
        cr,
        cam,
        gx - 0.42,
        gy + 0.34,
        gx + 0.40,
        gy + 0.82,
        0.0,
        0.62,
        (0.10, 0.14, 0.28, 1.0),
        (0.08, 0.12, 0.24, 1.0),
        (0.06, 0.09, 0.20, 1.0),
        0.48,
    );
    // Mini PC tower on left side of desk leg space
    draw_iso_box(
        cr,
        cam,
        gx - 0.35,
        gy - 0.82,
        gx + 0.10,
        gy - 0.56,
        0.0,
        0.52,
        (0.12, 0.16, 0.32, 1.0),
        (0.08, 0.11, 0.24, 1.0),
        (0.06, 0.09, 0.19, 1.0),
        0.50,
    );
    if status != AgentStatus::Stopped {
        let (pcx, pcy) = cam.to_screen(gx + 0.11, gy - 0.69, 0.38);
        cr.arc(pcx, pcy, 2.0, 0.0, 2.0 * PI);
        cr.set_source_rgba(desk.accent.0, desk.accent.1, desk.accent.2, 0.92);
        let _ = cr.fill();
    }

    // Overhang desktop slab
    draw_iso_box(
        cr,
        cam,
        gx - 0.48,
        gy - 0.88,
        gx + 0.48,
        gy + 0.88,
        0.60,
        0.70,
        (0.15, 0.22, 0.42, 1.0),
        (0.10, 0.15, 0.30, 1.0),
        (0.08, 0.12, 0.25, 1.0),
        if active { 0.88 } else { 0.48 },
    );

    // Glowing role LED trim strip
    let (e0x, e0y) = cam.to_screen(gx + 0.48, gy - 0.88, 0.65);
    let (e1x, e1y) = cam.to_screen(gx + 0.48, gy + 0.88, 0.65);
    cr.move_to(e0x, e0y);
    cr.line_to(e1x, e1y);
    cr.set_source_rgba(desk.accent.0, desk.accent.1, desk.accent.2, if active { 0.96 } else if status == AgentStatus::Stopped { 0.22 } else { 0.52 });
    cr.set_line_width(2.2);
    let _ = cr.stroke();

    // Monitor, keyboard, mouse, role mug, and crisp wastebasket
    draw_monitor(cr, cam, gx + 0.18, gy, 0.70, status, desk.accent, world.time_sec);
    // Keyboard
    draw_iso_box(
        cr,
        cam,
        gx - 0.26,
        gy - 0.26,
        gx - 0.06,
        gy + 0.26,
        0.70,
        0.74,
        (0.24, 0.30, 0.50, 1.0),
        (0.16, 0.20, 0.35, 1.0),
        (0.14, 0.18, 0.30, 1.0),
        0.35,
    );
    // Role Coffee Mug on right corner of desk
    draw_iso_box(
        cr,
        cam,
        gx - 0.20,
        gy + 0.44,
        gx - 0.06,
        gy + 0.58,
        0.70,
        0.84,
        (desk.accent.0, desk.accent.1, desk.accent.2, 1.0),
        (desk.accent.0 * 0.75, desk.accent.1 * 0.75, desk.accent.2 * 0.75, 1.0),
        (desk.accent.0 * 0.62, desk.accent.1 * 0.62, desk.accent.2 * 0.62, 1.0),
        0.4,
    );
    // Wastebasket beside desk
    draw_iso_box(
        cr,
        cam,
        gx - 0.24,
        gy + 0.98,
        gx + 0.06,
        gy + 1.28,
        0.0,
        0.36,
        (0.16, 0.50, 0.76, 1.0),
        (0.12, 0.38, 0.62, 1.0),
        (0.09, 0.28, 0.50, 1.0),
        0.42,
    );

    if active {
        let pulse = (world.time_sec * 3.4).sin() * 0.5 + 0.5;
        let (fx, fy) = cam.to_screen(gx, gy, 0.03);
        let rx = cam.tile_w * (0.86 + 0.14 * pulse);
        let ry = cam.tile_h * (0.86 + 0.14 * pulse);
        let _ = cr.save();
        cr.translate(fx, fy);
        cr.scale(1.0, ry / rx.max(1.0));
        cr.arc(0.0, 0.0, rx, 0.0, 2.0 * PI);
        cr.set_source_rgba(desk.accent.0, desk.accent.1, desk.accent.2, 0.36 + 0.28 * pulse);
        cr.set_line_width(1.8);
        let _ = cr.stroke();
        let _ = cr.restore();

        let (lx, ly) = cam.to_screen(gx, gy, 0.88);
        let glow = cairo::RadialGradient::new(lx, ly, 2.0, lx, ly, cam.tile_w * 0.98);
        glow.add_color_stop_rgba(0.0, desk.accent.0, desk.accent.1, desk.accent.2, 0.28 + 0.08 * pulse);
        glow.add_color_stop_rgba(1.0, desk.accent.0, desk.accent.1, desk.accent.2, 0.0);
        let _ = cr.set_source(&glow);
        cr.arc(lx, ly, cam.tile_w * 0.98, 0.0, 2.0 * PI);
        let _ = cr.fill();
    }

    let (cx, cy) = cam.to_screen(gx, gy, 0.55);
    let r = cam.tile_w * 0.88;
    out_boxes.push(HitBox {
        target: InteractiveTarget::AgentDesk(desk.agent_id.clone()),
        min_x: cx - r,
        min_y: cy - r * 0.92,
        max_x: cx + r,
        max_y: cy + r * 0.68,
        depth: gx + gy + 0.18,
        tooltip: format!("{} Workstation • Click to inspect desk, git worktree & assign tasks", desk.display_name),
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_pixel_character(
    cr: &cairo::Context,
    cam: &IsoCamera,
    world: &OfficeWorld,
    atlas: &mut PixelSpriteAtlas,
    out_boxes: &mut Vec<HitBox>,
    ch: &CharacterSim,
    hovered: bool,
    selected: bool,
) {
    let (gx, gy) = ch.pos;
    let base_z = if ch.seated_at_desk { 0.15 } else { 0.0 };
    let bounce = match ch.activity {
        CharacterActivity::Walking => (ch.anim_phase.sin().abs()) * 0.10,
        CharacterActivity::Celebrating | CharacterActivity::CompletingTask => (ch.anim_phase.sin().abs()) * 0.22,
        _ => (ch.anim_phase.sin()) * 0.018,
    };

    if !ch.seated_at_desk {
        draw_shadow_ellipse(cr, cam, gx, gy, 0.44, 0.44, 0.36);
    }

    let (sx, sy) = cam.to_screen(gx, gy, base_z + bounce);
    // Scaled cleanly for crisp 24x30 V2 pixel sprites
    let px_scale = (cam.tile_w / 32.0).clamp(1.15, 2.85);
    let sprite_w = SPRITE_W as f64 * px_scale;
    let sprite_h = SPRITE_H as f64 * px_scale;

    if hovered || selected {
        cr.arc(sx, sy - sprite_h * 0.45, sprite_w * 0.68, 0.0, 2.0 * PI);
        cr.set_source_rgba(
            ch.appearance.accent.0,
            ch.appearance.accent.1,
            ch.appearance.accent.2,
            if selected { 0.32 } else { 0.20 },
        );
        let _ = cr.fill();
    }

    let blink = ((world.time_sec + ch.anim_phase * 0.3) % 4.5) > 4.35;
    let pose = SpritePose::from_activity(ch.activity, ch.anim_phase, blink, ch.seated_at_desk);
    let surf = atlas.get_character_sprite(&ch.id, &ch.appearance, pose);

    let flip_x = matches!(ch.facing, FacingDir::SW | FacingDir::NW);
    let _ = cr.save();
    cr.translate(sx, sy);
    if flip_x {
        cr.scale(-px_scale, px_scale);
    } else {
        cr.scale(px_scale, px_scale);
    }
    let _ = cr.set_source_surface(surf, -(SPRITE_W as f64) * 0.5, -(SPRITE_H as f64) + 3.0);
    cr.source().set_filter(cairo::Filter::Nearest);
    let _ = cr.paint();
    let _ = cr.restore();

    let hy = sy - sprite_h * 0.88;
    let u = px_scale / 1.7;

    if ch.activity == CharacterActivity::ErrorAlert {
        let pulse = (world.time_sec * 6.0).sin() * 0.5 + 0.5;
        draw_badge_pill(
            cr,
            sx,
            hy - 14.0 * u,
            "! ERROR",
            (1.0, 0.25 + 0.15 * pulse, 0.35),
        );
    } else if ch.activity == CharacterActivity::Thinking {
        let bx = sx;
        let by = hy - 12.0 * u;
        draw_rounded_rect(cr, bx - 14.0 * u, by - 7.5 * u, 28.0 * u, 14.0 * u, 4.5 * u);
        cr.set_source_rgba(0.08, 0.14, 0.32, 0.94);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0.32, 0.86, 1.0, 0.84);
        cr.set_line_width(1.1);
        let _ = cr.stroke();
        for d in 0..3 {
            let phase = (world.time_sec * 4.5 - d as f64 * 0.6).sin() * 0.5 + 0.5;
            cr.set_source_rgba(0.35, 0.92, 1.0, 0.45 + 0.55 * phase);
            let dot_sz = (2.8 + 1.2 * phase) * u;
            cr.rectangle(bx + (d as f64 - 1.0) * 6.0 * u - dot_sz * 0.5, by - dot_sz * 0.5, dot_sz, dot_sz);
            let _ = cr.fill();
        }
    } else if let Some((ref msg, _)) = ch.bubble {
        draw_speech_bubble(cr, sx, hy - 13.0 * u, msg, ch.appearance.accent);
    }

    let target = if ch.is_manager {
        InteractiveTarget::ManagerDesk
    } else {
        InteractiveTarget::AgentCharacter(ch.id.clone())
    };
    out_boxes.push(HitBox {
        target,
        min_x: sx - sprite_w * 0.56,
        min_y: sy - sprite_h - 6.0,
        max_x: sx + sprite_w * 0.56,
        max_y: sy + 6.0,
        depth: gx + gy + 0.5,
        tooltip: format!(
            "{} ({}) • {} • Click to open Agent Profile & Controls",
            ch.display_name,
            ch.role_short,
            ch.activity.label()
        ),
    });
}

fn draw_workstation_plates(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    let (mx, my) = cam.to_screen(4.05, 2.75, 0.10);
    let mgr_label = if world.metrics.pending_gates > 0 {
        format!("Mgr • {} Gate", world.metrics.pending_gates)
    } else {
        "Manager".into()
    };
    draw_badge_pill(cr, mx, my, &mgr_label, (0.22, 0.84, 1.0));

    for (idx, d) in world.desks.iter().enumerate() {
        let ch = world.agents.iter().find(|a| a.id == d.agent_id);
        let (px, py) = cam.to_screen(d.desk_gx + 0.78, d.desk_gy + 0.12, 0.10);
        let prefix = match d.role {
            AgentRole::Architect => format!("#{} Arch", idx + 1),
            AgentRole::Developer => format!("#{} Dev", idx + 1),
            AgentRole::Tester => format!("#{} QA", idx + 1),
            AgentRole::Reviewer => format!("#{} Rev", idx + 1),
        };
        let (status_tag, col) = match ch.map(|c| c.status) {
            Some(AgentStatus::Running) => (
                format!("{prefix} • {}", ch.map(|c| c.elapsed_text.as_str()).unwrap_or("RUN")),
                (0.20, 0.94, 0.68),
            ),
            Some(AgentStatus::Idle) => {
                if ch.is_some_and(|c| c.celebrate_until > 0.0) {
                    (format!("{prefix} • Done"), (0.24, 0.96, 0.78))
                } else {
                    (prefix, d.accent)
                }
            }
            Some(AgentStatus::Paused | AgentStatus::PausedRateLimit) => {
                (format!("{prefix} • Paused"), (1.0, 0.70, 0.24))
            }
            Some(AgentStatus::AuthError | AgentStatus::Error) => {
                (format!("{prefix} • Err!"), (1.0, 0.42, 0.40))
            }
            _ => (format!("{prefix} • Off"), (0.56, 0.62, 0.78)),
        };
        draw_badge_pill(cr, px, py, &status_tag, col);

        let online = ch.is_some_and(|c| c.account_online);
        let _ = cr.save();
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(10.5);
        if let Ok(ext) = cr.text_extents(&status_tag) {
            let dot_x = px - ext.width() * 0.5 - 12.0;
            cr.arc(dot_x, py, 3.2, 0.0, 2.0 * PI);
            if online {
                cr.set_source_rgb(0.25, 0.95, 0.62);
            } else {
                cr.set_source_rgb(0.95, 0.42, 0.42);
            }
            let _ = cr.fill();
        }
        let _ = cr.restore();
    }
}

fn draw_comms_beams(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    for beam in &world.beams {
        // Endpoint pulse rings on floor
        for pos in [beam.from_pos, beam.to_pos] {
            let (fx, fy) = cam.to_screen(pos.0, pos.1, 0.04);
            let r = cam.tile_w * (0.24 + 0.14 * beam.orb_t);
            cr.arc(fx, fy, r, 0.0, 2.0 * PI);
            cr.set_source_rgba(beam.color.0, beam.color.1, beam.color.2, (1.0 - beam.orb_t) * 0.55);
            cr.set_line_width(1.6);
            let _ = cr.stroke();
        }

        let (ax, ay) = cam.to_screen(beam.from_pos.0, beam.from_pos.1, 1.45);
        let (bx, by) = cam.to_screen(beam.to_pos.0, beam.to_pos.1, 1.45);
        let lane_sign = if beam.lane % 2 == 0 { 1.0 } else { -1.0 };
        let lane_step = beam.lane.div_ceil(2) as f64;
        let mx = (ax + bx) * 0.5 + lane_sign * lane_step * cam.tile_w * 0.34;
        let my = (ay + by) * 0.5 - cam.tile_h * (1.80 + (beam.lane as f64) * 0.52);

        cr.move_to(ax, ay);
        cr.curve_to(mx, my, mx, my, bx, by);
        cr.set_source_rgba(beam.color.0, beam.color.1, beam.color.2, 0.34);
        cr.set_line_width(5.5);
        let _ = cr.stroke_preserve();
        cr.set_source_rgba(beam.color.0, beam.color.1, beam.color.2, 0.94);
        cr.set_line_width(2.0);
        let _ = cr.stroke();

        // Dual staggered traveling data orbs
        for shift in [0.0, 0.5] {
            let t = (beam.orb_t + shift) % 1.0;
            let omt = 1.0 - t;
            let ox = omt * omt * ax + 2.0 * omt * t * mx + t * t * bx;
            let oy = omt * omt * ay + 2.0 * omt * t * my + t * t * by;
            cr.arc(ox, oy, 4.8, 0.0, 2.0 * PI);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.96);
            let _ = cr.fill();
            cr.arc(ox, oy, 8.8, 0.0, 2.0 * PI);
            cr.set_source_rgba(beam.color.0, beam.color.1, beam.color.2, 0.42);
            let _ = cr.fill();
        }

        draw_badge_pill(cr, mx, my - 5.0, &beam.tag, beam.color);
    }
}

fn draw_particles_and_popups(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    for pt in &world.particles {
        let alpha = (1.0 - pt.age / pt.life).clamp(0.0, 1.0);
        let (px, py) = cam.to_screen(pt.gx, pt.gy, pt.gz);
        cr.set_source_rgba(pt.color.0, pt.color.1, pt.color.2, alpha);
        cr.rectangle(px - 2.5, py - 2.5, 5.0, 5.0);
        let _ = cr.fill();
    }

    for pop in &world.popups {
        let alpha = (1.0 - (pop.age / pop.duration).powf(2.0)).clamp(0.0, 1.0);
        let (px, py) = cam.to_screen(pop.gx, pop.gy, pop.gz);
        let _ = cr.save();
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(11.5);
        if let Ok(ext) = cr.text_extents(&pop.text) {
            let bw = ext.width() + 18.0;
            let bh = 20.0;
            let bx = px - bw * 0.5;
            let by = py - bh * 0.68;
            draw_rounded_rect(cr, bx, by, bw, bh, bh * 0.5);
            cr.set_source_rgba(0.03, 0.06, 0.14, alpha * 0.84);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(pop.color.0, pop.color.1, pop.color.2, alpha * 0.78);
            cr.set_line_width(1.15);
            let _ = cr.stroke();

            cr.set_source_rgba(pop.color.0, pop.color.1, pop.color.2, alpha);
            cr.move_to(px - ext.width() * 0.5, py);
            let _ = cr.show_text(&pop.text);
        }
        let _ = cr.restore();
    }
}

fn draw_zone_labels(cr: &cairo::Context, cam: &IsoCamera, world: &OfficeWorld) {
    let it_y = if world.desks.len() > 4 { 5.82 } else { 11.75 };
    let mut zones = vec![
        ("MANAGER", 3.1, 4.95, (0.35, 0.82, 1.0)),
        ("IT DESKS", 9.2, it_y, (0.36, 0.88, 0.96)),
        ("MEETING", 2.9, 12.4, (0.72, 0.54, 1.0)),
        ("SERVER", 15.2, 5.1, (0.64, 0.48, 1.0)),
        ("LOUNGE", 15.3, 12.9, (0.28, 0.90, 0.86)),
    ];
    if world.desks.len() > 4 {
        let rows = world.effective_grid_rows();
        zones.push((
            "AGENTS 5+",
            9.2,
            (rows - 0.65).max(15.2),
            (0.92, 0.44, 0.86),
        ));
    }
    let _ = cr.save();
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(9.5);
    for (lbl, gx, gy, col) in zones {
        let (sx, sy) = cam.to_screen(gx, gy, 0.05);
        if let Ok(ext) = cr.text_extents(lbl) {
            cr.set_source_rgba(col.0, col.1, col.2, 0.48);
            cr.move_to(sx - ext.width() * 0.5, sy);
            let _ = cr.show_text(lbl);
        }
    }
    let _ = cr.restore();
}

fn draw_speech_bubble(cr: &cairo::Context, cx: f64, cy: f64, text: &str, border_col: (f64, f64, f64)) {
    draw_badge_pill(cr, cx, cy, text, border_col);
    // Small downward triangle pointer
    cr.move_to(cx - 4.0, cy + 9.0);
    cr.line_to(cx + 4.0, cy + 9.0);
    cr.line_to(cx, cy + 14.0);
    cr.close_path();
    cr.set_source_rgba(border_col.0, border_col.1, border_col.2, 0.85);
    let _ = cr.fill();
}

fn draw_badge_pill(cr: &cairo::Context, cx: f64, cy: f64, text: &str, border_col: (f64, f64, f64)) {
    let _ = cr.save();
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(10.5);
    if let Ok(ext) = cr.text_extents(text) {
        let pad_x = 8.0;
        let bw = ext.width() + pad_x * 2.0 + 10.0;
        let bh = 19.0;
        // Soft drop shadow
        draw_rounded_rect(cr, cx - bw * 0.5 + 1.0, cy - bh * 0.5 + 2.0, bw, bh, bh * 0.5);
        cr.set_source_rgba(0.01, 0.02, 0.06, 0.45);
        let _ = cr.fill();

        draw_rounded_rect(cr, cx - bw * 0.5, cy - bh * 0.5, bw, bh, bh * 0.5);
        cr.set_source_rgba(0.05, 0.09, 0.19, 0.92);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(border_col.0, border_col.1, border_col.2, 0.85);
        cr.set_line_width(1.25);
        let _ = cr.stroke();

        cr.set_source_rgba(0.95, 0.98, 1.0, 0.98);
        cr.move_to(cx - ext.width() * 0.5 + 3.0, cy + ext.height() * 0.5 - 1.0);
        let _ = cr.show_text(text);
    }
    let _ = cr.restore();
}

fn draw_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}
