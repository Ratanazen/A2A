//! V2 Cached 2D Pixel Art RPG Sprite Atlas (24x30) for Neo A2A Desktop.
//! Generates shaded ARGB32 `cairo::ImageSurface` sprites from 24x30 pixel-grid templates
//! and blits them with `cairo::Filter::Nearest` for crisp isometric RPG pixel art.

use crate::ui::office_sim::{CharacterActivity, CharacterAppearance};
use gtk4::cairo;
use std::collections::HashMap;

pub const SPRITE_W: i32 = 24;
pub const SPRITE_H: i32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpritePose {
    Idle0,
    Idle1,
    SitIdle0,
    SitIdle1,
    Walk0,
    Walk1,
    Walk2,
    Walk3,
    Work0,
    Work1,
    Work2,
    Read0,
    Read1,
    Think,
    Comm,
    Complete,
    Error,
    Lounge,
}

impl SpritePose {
    pub fn from_activity(act: CharacterActivity, phase: f64, blink: bool, seated: bool) -> Self {
        let step4 = ((phase as i64).abs() % 4) as usize;
        let step3 = ((phase as i64).abs() % 3) as usize;
        let step2 = ((phase as i64).abs() % 2) == 0;
        match act {
            CharacterActivity::Walking => match step4 {
                0 => Self::Walk0,
                1 => Self::Walk1,
                2 => Self::Walk2,
                _ => Self::Walk3,
            },
            CharacterActivity::Typing => match step3 {
                0 => Self::Work0,
                1 => Self::Work1,
                _ => Self::Work2,
            },
            CharacterActivity::ReadingDocs => {
                if step2 { Self::Read0 } else { Self::Read1 }
            }
            CharacterActivity::Thinking => Self::Think,
            CharacterActivity::Communicating => Self::Comm,
            CharacterActivity::CompletingTask | CharacterActivity::Celebrating => Self::Complete,
            CharacterActivity::ErrorAlert => Self::Error,
            CharacterActivity::Lounging => Self::Lounge,
            CharacterActivity::SittingIdle | CharacterActivity::AwayOffline => {
                if seated {
                    if blink || !step2 { Self::SitIdle1 } else { Self::SitIdle0 }
                } else if blink || !step2 {
                    Self::Idle1
                } else {
                    Self::Idle0
                }
            }
        }
    }
}

fn hair_rows(hair_style: u8) -> (&'static str, &'static str, &'static str, &'static str) {
    // Each row strictly 24 characters wide
    match hair_style % 5 {
        1 => (
            // Architect: Neat parted executive hair
            ".......OOOOOOOOOO.......",
            ".....OOHHHHHhHHHHOO.....",
            "....OOHhHHHHHHHHddOO....",
            "....OHHHhhdSSdHHHHHO....",
        ),
        2 => (
            // Developer: Spiky cyber-tuft
            "......OO..OOOO..OO......",
            "....OOHHOOHHHhOOHHOO....",
            "....OHHHhHHHHHHhhHHO....",
            "....OHHddHHdSdHHddHO....",
        ),
        3 => (
            // Tester / QA: Layered bob cut
            "......OOOOOOOOOOOO......",
            "....OOHHHHHhhHHHHHOO....",
            "...OOHhHHHHHHHHHHddOO...",
            "...OHHHdHHHHHHHHdHHHO...",
        ),
        4 => (
            // Reviewer: Swept distinguished fringe
            "......OOOOOOOOOOO.......",
            "....OOHHHHHHHHHhhOO.....",
            "....OOHhHHHHHHHdHHHO....",
            "....OHHHHhddSSSSdHHO....",
        ),
        _ => (
            // Manager HQ: Classic executive crown
            "......OOOOOOOOOOOO......",
            ".....OOHHHhhHHHHHOO.....",
            "....OOHHHHHHHHHHddOO....",
            "....OHHHhhSSSSddHHHO....",
        ),
    }
}

fn template_for_pose(pose: SpritePose, hair_style: u8) -> [&'static str; 30] {
    let (h0, h1, h2, h3) = hair_rows(hair_style);
    match pose {
        SpritePose::Idle0 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTAAAAtTTTTSOO..",
            "...OOSTTTTAAAATTTTtSOO..",
            "...OOsTTTTtAAtTTTTtsOO..",
            "...OO.OOOOOBBOOOOO..OO..",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Idle1 => [
            "........................",
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSssSSssSSssHO....",
            "....OOSSssSSssSSssOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTAAAAtTTTTSOO..",
            "...OOSTTTTAAAATTTTtSOO..",
            "...OOsTTTTtAAtTTTTtsOO..",
            "...OO.OOOOOBBOOOOO..OO..",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::SitIdle0 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTAAAAtTTTTSOO..",
            "...OOSTTTTAAAATTTTtSOO..",
            "....OOssTTTTTTTTssOO....",
            "......OOOOOBBOOOOO......",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::SitIdle1 => [
            "........................",
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSssSSssSSssHO....",
            "....OOSSssSSssSSssOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTAAAAtTTTTSOO..",
            "...OOSTTTTAAAATTTTtSOO..",
            "....OOssTTTTTTTTssOO....",
            "......OOOOOBBOOOOO......",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Walk0 => [
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            "...OOOOLLTTTTTTLLOO.....",
            "..OOSTTTTAAAATTTTtOO....",
            "..OOsTTTTAAAAtTTTTSOO...",
            "...OO.OTTTTTTTtTTTtSOO..",
            "......OTTTTBBtTTssOO....",
            "......OOOOOOOOOOOO......",
            ".....OOPPPO..OOPPPO.....",
            "....OOPPPO....OOPPPO....",
            "....OOPPO......OOPPO....",
            "...OOppO........OOppO...",
            "...OOOO..........OOOO...",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Walk1 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "....OOTTTTAAAAtTTTtOO...",
            "....OOsTTTAAAATTTTtsO...",
            ".....OOOOOOBBOOOOOO.....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Walk2 => [
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOOOO...",
            "....OOTTTTAAAATTTTTSOO..",
            "...OOSTTTTtAAATTTTtsOO..",
            "..OOSTTTTtTTTTTTTO.OO...",
            "...OOssTTTBBTTTTO.......",
            "......OOOOOOOOOOOO......",
            ".....OOPPPO..OOPPPO.....",
            "....OOPPPO....OOPPPO....",
            "....OOPPO......OOPPO....",
            "...OOppO........OOppO...",
            "...OOOO..........OOOO...",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Walk3 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "....OOSTTTAAAAtTTTTSO...",
            "....OOsTTTAAAATTTTtsO...",
            ".....OOOOOOBBOOOOOO.....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            ".......OOppO.OOppO......",
            ".......OOOO..OOOO.......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Work0 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "..OOOTTTTTAAAAtTTTTtOO..",
            ".OOSTTTTTtAAAAtTTTTtSOO.",
            ".OOs..OOOOOBBOOOOO..sOO.",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Work1 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "..OOSTTTTTAAAAtTTTTtOO..",
            ".OOs..TTTTAAAATTTTtSOO..",
            "......OOOOOBBOOOOO..sOO.",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Work2 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOTTTTTAAAAtTTTTtSOO.",
            "..OOSTTTTTAAAATTTT..sOO.",
            "..OOs.OOOOOBBOOOOO......",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Read0 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTTTTTTTTTTSOO..",
            "...OOsOOMMMMMMMMmOOssOO.",
            ".....OOMMmmMMMMMmMOO....",
            ".....OOMMMMMMMMMMMOO....",
            "......OOOOOBBOOOOO......",
            "......OOPPPPPPPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Read1 => [
            "........................",
            "........................",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTTTTTTTTTTSOO..",
            "...OOsOOMmMMMMMmmOOssOO.",
            ".....OOMMMMMMMMMmmOO....",
            ".....OOMMmMMMMMmMMOO....",
            "......OOOOOBBOOOOO......",
            "......OOPPPPPPPPOO......",
            "......OOppp..pppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Think => [
            "..........AA............",
            "............AA..........",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSSSssSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOO...",
            "...OOSTTTTAAAAtTTTtSOO..",
            "...OOsTTTTAAAATTTT.SOO..",
            "....OO.OOOOBBOOOOOOO....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Comm => [
            "...............mAA......",
            ".................mAA....",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOOO..",
            "...OOSTTTTAAAAtTTTTSOO..",
            "...OOsTTTTAAAATTTTtSO...",
            "....OO.OOOOBBOOOOOO.....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Complete => [
            ".mA..................Am.",
            "..AA................AA..",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSWESSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".SO..OOSSSSssSSSSOO..OS.",
            ".SOOO.OOSSSSSSSSOO.OOOS.",
            "..OOTTOOOOOOOOOOOOTTOO..",
            "....OOTTTTAAAATTTTtOO...",
            ".....OOTTTAAAAtTTtOO....",
            ".....OOTTTAAAATTTTtO....",
            "......OOOOOBBOOOOOO.....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Error => [
            ".......XX......XX.......",
            ".........XXXXXX.........",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSXESSssEXSSHO....",
            "....OOSSXESSssEXSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            "..OOO.OOLLTTTTTTLLOO.OOO",
            ".OSsOOOTTTTAAAATTTTtOOSS",
            ".OO..OOTTTTAAAAtTTtOO.OO",
            ".....OOTTTTAAAATTTTtO...",
            "......OOOOOBBOOOOOO.....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
        SpritePose::Lounge => [
            "................K.m.....",
            "...............m........",
            h0,
            h1,
            h2,
            h3,
            "....OHdSSSSSSSSSSdHO....",
            "....OHSSssSSssEWSSHO....",
            "....OOSSWESSssEWSSOO....",
            "....OOcSSSSSSSSSScOO....",
            ".....OOSSSSssSSSSOO.....",
            "......OOSSSSSSSSOO......",
            ".......OOOOOOOOOO.......",
            ".....OOLLTTTTTTLLOO.....",
            "....OOTTTTAAAATTTTtOOKK.",
            "...OOSTTTTAAAAtTTTtOKCK.",
            "...OOsTTTTAAAATTTTtOOKK.",
            "....OO.OOOOBBOOOOOOO....",
            "......OOPPPPPPPPOO......",
            "......OOPPpoooPPOO......",
            "......OOPPo..oPPOO......",
            "......OOppO..OppOO......",
            "......OOOO....OOOO......",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
            "........................",
        ],
    }
}

fn clamp_u8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn write_px(buf: &mut [u8], stride: usize, x: usize, y: usize, rgba: (f64, f64, f64, f64)) {
    let (r, g, b, a) = rgba;
    let idx = y * stride + x * 4;
    if idx + 3 >= buf.len() {
        return;
    }
    // Cairo ARGB32 little-endian premultiplied: [B, G, R, A]
    let au = clamp_u8(a);
    buf[idx] = clamp_u8(b * a);
    buf[idx + 1] = clamp_u8(g * a);
    buf[idx + 2] = clamp_u8(r * a);
    buf[idx + 3] = au;
}

fn build_character_surface(app: &CharacterAppearance, pose: SpritePose) -> cairo::ImageSurface {
    let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, SPRITE_W, SPRITE_H)
        .expect("cairo image surface");
    let stride = surf.stride() as usize;
    let rows = template_for_pose(pose, app.hair_style);

    {
        let mut data = surf.data().expect("surface data");
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().take(SPRITE_W as usize).enumerate() {
                let col: Option<(f64, f64, f64)> = match ch {
                    'O' => Some((0.04, 0.06, 0.14)),
                    'o' => Some((0.08, 0.11, 0.22)),
                    'H' => Some(app.hair),
                    'h' => Some((
                        (app.hair.0 * 1.28).min(1.0),
                        (app.hair.1 * 1.28).min(1.0),
                        (app.hair.2 * 1.28).min(1.0),
                    )),
                    'd' => Some((app.hair.0 * 0.72, app.hair.1 * 0.72, app.hair.2 * 0.72)),
                    'S' => Some(app.skin),
                    's' => Some((app.skin.0 * 0.82, app.skin.1 * 0.80, app.skin.2 * 0.78)),
                    'c' => Some((
                        (app.skin.0 * 1.04).min(1.0),
                        app.skin.1 * 0.72,
                        app.skin.2 * 0.72,
                    )),
                    'W' => Some((0.96, 0.98, 1.00)),
                    'E' => Some((0.06, 0.08, 0.18)),
                    'T' => Some(app.top),
                    't' => Some((app.top.0 * 0.72, app.top.1 * 0.72, app.top.2 * 0.74)),
                    'L' => Some((
                        (app.top.0 * 1.18 + 0.06).min(1.0),
                        (app.top.1 * 1.18 + 0.06).min(1.0),
                        (app.top.2 * 1.18 + 0.08).min(1.0),
                    )),
                    'A' => Some(app.accent),
                    'a' => Some((app.accent.0 * 0.75, app.accent.1 * 0.75, app.accent.2 * 0.80)),
                    'P' => Some(app.pants),
                    'p' => Some((0.06, 0.08, 0.16)),
                    'B' => Some((0.88, 0.90, 0.96)),
                    'M' => Some((0.24, 0.86, 1.00)),
                    'm' => Some((0.76, 0.98, 1.00)),
                    'K' => Some((0.88, 0.93, 0.99)),
                    'C' => Some((0.68, 0.38, 0.20)),
                    'X' => Some((1.00, 0.28, 0.34)),
                    _ => None,
                };
                if let Some((r, g, b)) = col {
                    write_px(&mut data, stride, x, y, (r, g, b, 1.0));
                }
            }
        }

        // Compute top eye row for this pose so overlays track breathing/walk bounce cleanly
        let eye_y = match pose {
            SpritePose::Walk0 | SpritePose::Walk2 => 6,
            SpritePose::Idle1 | SpritePose::SitIdle1 => 8,
            _ => 7,
        };

        // Crisp V2 Glasses with bright cyan/silver rim + specular lens sheen
        if app.has_glasses {
            for gx in [7, 8, 9, 10, 13, 14, 15, 16] {
                write_px(&mut data, stride, gx, eye_y - 1, (0.70, 0.95, 1.0, 0.88));
            }
            for gx in [7, 10, 11, 12, 13, 16] {
                write_px(&mut data, stride, gx, eye_y, (0.62, 0.90, 1.0, 0.86));
            }
            write_px(&mut data, stride, 8, eye_y + 1, (0.85, 0.98, 1.0, 0.45));
            write_px(&mut data, stride, 14, eye_y + 1, (0.85, 0.98, 1.0, 0.45));
        }

        // Crisp V2 Headset earcups + mic boom
        if app.has_headset {
            for dy in [0, 1, 2] {
                write_px(&mut data, stride, 4, eye_y - 1 + dy, (app.accent.0, app.accent.1, app.accent.2, 1.0));
                write_px(&mut data, stride, 19, eye_y - 1 + dy, (app.accent.0, app.accent.1, app.accent.2, 1.0));
            }
            write_px(&mut data, stride, 5, eye_y, (0.92, 0.98, 1.0, 0.9));
            write_px(&mut data, stride, 18, eye_y, (0.92, 0.98, 1.0, 0.9));
            write_px(&mut data, stride, 18, eye_y + 2, (app.accent.0, app.accent.1, app.accent.2, 0.95));
            write_px(&mut data, stride, 16, eye_y + 3, (0.80, 0.96, 1.0, 0.95));
        }

        // Subtle cyan monitor light cast onto face/chest during Work frames
        if matches!(pose, SpritePose::Work0 | SpritePose::Work1 | SpritePose::Work2) {
            for cx in [10, 11, 12, 13] {
                write_px(&mut data, stride, cx, eye_y + 3, (0.55, 0.94, 1.0, 0.25));
            }
        }
    }
    surf
}

#[derive(Default)]
pub struct PixelSpriteAtlas {
    cache: HashMap<(String, SpritePose), cairo::ImageSurface>,
}

impl PixelSpriteAtlas {
    pub fn get_character_sprite(
        &mut self,
        id: &str,
        app: &CharacterAppearance,
        pose: SpritePose,
    ) -> &cairo::ImageSurface {
        let key = (id.to_string(), pose);
        self.cache
            .entry(key)
            .or_insert_with(|| build_character_surface(app, pose))
    }
}
