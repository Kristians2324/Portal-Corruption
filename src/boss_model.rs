// Generated & extended from Blender `hoglin_sovereign.blend` / `boss_spec.json`
// so Horizon `ModelPart` geometry & UVs match the Blender sculpt 1:1.

use mod_api::{
    ClientHost, CubeDeformation, CubeListBuilder, Identifier, LayerDefinition, MeshDefinition,
    MobRender, ModelPart, PartPose, PayloadCodec, RenderLivingPreEvent, RuntimeSprite,
    TextureAtlas,
};
use std::collections::HashMap;
use std::f32::consts::PI;

pub const BOSS_LAYER_ID: &str = "rift_bleed:hoglin_sovereign#main";
pub const BOSS_SPRITE_PHASE1: &str = "rift_bleed:gui/hoglin_sovereign";
pub const BOSS_SPRITE_PHASE2: &str = "rift_bleed:gui/hoglin_sovereign_enraged";
pub const BOSS_PAYLOAD_ID: &str = "rift_bleed:boss_anim";

pub use crate::boss_textures::{BOSS_PNG_PHASE1, BOSS_PNG_PHASE2};

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BossAction {
    #[default]
    Idle = 0,
    OverheadSlam = 1,
    SweepCleave = 2,
    TuskCharge = 3,
    SeismicLeap = 4,
    PhaseRoar = 5,
}

impl BossAction {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::OverheadSlam,
            2 => Self::SweepCleave,
            3 => Self::TuskCharge,
            4 => Self::SeismicLeap,
            5 => Self::PhaseRoar,
            _ => Self::Idle,
        }
    }
}

/// Compact server -> client animation & phase sync packet (`entity_id` encoded as `i32` for `PayloadCodec`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PayloadCodec)]
pub struct BossAnimPacket {
    pub entity_id: i32,
    pub phase: u8,
    pub action: u8,
    pub action_tick: u8,
    pub action_max: u8,
}

#[derive(Default)]
pub struct ClientBossRenderer {
    pub baked: Option<ModelPart>,
    pub states: HashMap<u32, BossAnimPacket>,
}

impl ClientBossRenderer {
    pub fn reset_world(&mut self) {
        self.states.clear();
    }

    pub fn ensure_baked(&mut self, host: &dyn ClientHost) -> Option<&mut ModelPart> {
        if self.baked.is_none() {
            self.baked = host.bake_layer(BOSS_LAYER_ID);
        }
        self.baked.as_mut()
    }
}

pub fn register_sprites(sprites: &mut Vec<RuntimeSprite>) {
    for (id_str, bytes) in [
        (BOSS_SPRITE_PHASE1, BOSS_PNG_PHASE1),
        (BOSS_SPRITE_PHASE2, BOSS_PNG_PHASE2),
    ] {
        if let Ok(id) = Identifier::parse(id_str) {
            sprites.push(RuntimeSprite {
                atlas: TextureAtlas::Gui,
                id,
                png: bytes.to_vec(),
            });
        }
    }
}

pub fn create_body_layer() -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();

    let mut torso_cubes = CubeListBuilder::create();
    torso_cubes = torso_cubes.tex_offs(152, 32);
    torso_cubes = torso_cubes.add_box([-9.5, -8.0, -6.0], [2e+01, 9e+00, 1e+01]);
    torso_cubes = torso_cubes.tex_offs(0, 80);
    torso_cubes = torso_cubes.add_box([-1e+01, -4.0, -6.5], [2e+01, 4e+00, 1e+01]);
    torso_cubes = torso_cubes.tex_offs(188, 97);
    torso_cubes = torso_cubes.add_box([-3.0, -5.0, -7.5], [6e+00, 5e+00, 2e+00]);
    torso_cubes = torso_cubes.tex_offs(150, 97);
    torso_cubes = torso_cubes.add_box([-5.0, 0.0, -6.8], [1e+01, 6e+00, 2e+00]);
    torso_cubes = torso_cubes.tex_offs(146, 0);
    torso_cubes = torso_cubes.add_box([-1.3e+01, -2.4e+01, -7.5], [3e+01, 2e+01, 2e+01]);
    torso_cubes = torso_cubes.tex_offs(64, 0);
    torso_cubes = torso_cubes.add_box_with([-1.3e+01, -2.4e+01, -7.5], [3e+01, 2e+01, 2e+01], CubeDeformation::new(0.35));
    torso_cubes = torso_cubes.tex_offs(164, 62);
    torso_cubes = torso_cubes.add_box([-1e+01, -2.8e+01, -4.0], [2e+01, 5e+00, 1e+01]);
    torso_cubes = torso_cubes.tex_offs(190, 80);
    torso_cubes = torso_cubes.add_box([-1.5, -3.2e+01, -3.0], [3e+00, 5e+00, 1e+01]);
    torso_cubes = torso_cubes.tex_offs(152, 62);
    torso_cubes = torso_cubes.add_box([-1.5, -2.7e+01, 7.5], [3e+00, 2e+01, 3e+00]);
    let torso = mesh.add_or_replace_child(
        root,
        "torso",
        torso_cubes,
        PartPose::offset_and_rotation(0.0, 5.0, 0.0, 0.09, 0.0, 0.0),
    );

    let mut head_cubes = CubeListBuilder::create();
    head_cubes = head_cubes.tex_offs(214, 32);
    head_cubes = head_cubes.add_box([-5.5, -9.5, -5.0], [1e+01, 1e+01, 1e+01]);
    head_cubes = head_cubes.tex_offs(0, 110);
    head_cubes = head_cubes.add_box([-5.5, -1e+01, -5.6], [1e+01, 2e+00, 2e+00]);
    head_cubes = head_cubes.tex_offs(204, 97);
    head_cubes = head_cubes.add_box([-3.0, -4.0, -6.8], [6e+00, 4e+00, 2e+00]);
    head_cubes = head_cubes.tex_offs(54, 97);
    head_cubes = head_cubes.add_box([-1.5, -1.2e+01, -3.5], [3e+00, 3e+00, 8e+00]);
    let head = mesh.add_or_replace_child(
        torso,
        "head",
        head_cubes,
        PartPose::offset_and_rotation(0.0, -2.4e+01, -4.0, 0.08, 0.0, 0.0),
    );

    let mut left_ear_cubes = CubeListBuilder::create();
    left_ear_cubes = left_ear_cubes.tex_offs(40, 97);
    left_ear_cubes = left_ear_cubes.add_box([0.0, 0.0, -2.5], [2e+00, 7e+00, 5e+00]);
    left_ear_cubes = left_ear_cubes.tex_offs(228, 97);
    left_ear_cubes = left_ear_cubes.add_box([0.2, 4.0, -1.5], [2e+00, 2e+00, 3e+00]);
    let _left_ear = mesh.add_or_replace_child(
        head,
        "left_ear",
        left_ear_cubes,
        PartPose::offset_and_rotation(5.2, -7.0, -0.5, 0.0, 0.0, -0.44),
    );

    let mut right_ear_cubes = CubeListBuilder::create();
    right_ear_cubes = right_ear_cubes.tex_offs(76, 97);
    right_ear_cubes = right_ear_cubes.set_mirror(true);
    right_ear_cubes = right_ear_cubes.add_box([-2.0, 0.0, -2.5], [2e+00, 6e+00, 5e+00]);
    right_ear_cubes = right_ear_cubes.set_mirror(false);
    let _right_ear = mesh.add_or_replace_child(
        head,
        "right_ear",
        right_ear_cubes,
        PartPose::offset_and_rotation(-5.2, -7.0, -0.5, 0.0, 0.0, 0.44),
    );

    let mut left_tusk_cubes = CubeListBuilder::create();
    left_tusk_cubes = left_tusk_cubes.tex_offs(220, 97);
    left_tusk_cubes = left_tusk_cubes.add_box([-1.0, -3.5, -1.0], [2e+00, 4e+00, 2e+00]);
    let _left_tusk = mesh.add_or_replace_child(
        head,
        "left_tusk",
        left_tusk_cubes,
        PartPose::offset_and_rotation(3.5, -1.5, -6.3, 0.25, 0.0, 0.14),
    );

    let mut right_tusk_cubes = CubeListBuilder::create();
    right_tusk_cubes = right_tusk_cubes.tex_offs(220, 97);
    right_tusk_cubes = right_tusk_cubes.add_box([-1.0, -4.5, -1.0], [2e+00, 5e+00, 2e+00]);
    let _right_tusk = mesh.add_or_replace_child(
        head,
        "right_tusk",
        right_tusk_cubes,
        PartPose::offset_and_rotation(-3.5, -1.5, -6.3, 0.25, 0.0, -0.14),
    );

    let mut left_arm_cubes = CubeListBuilder::create();
    left_arm_cubes = left_arm_cubes.tex_offs(0, 62);
    left_arm_cubes = left_arm_cubes.add_box([-4.5, -4.5, -5.5], [1e+01, 7e+00, 1e+01]);
    left_arm_cubes = left_arm_cubes.tex_offs(174, 97);
    left_arm_cubes = left_arm_cubes.add_box([1.5, -8.5, -2.0], [3e+00, 4e+00, 4e+00]);
    left_arm_cubes = left_arm_cubes.tex_offs(36, 32);
    left_arm_cubes = left_arm_cubes.add_box([-4.5, 0.0, -4.5], [9e+00, 2e+01, 9e+00]);
    left_arm_cubes = left_arm_cubes.tex_offs(150, 80);
    left_arm_cubes = left_arm_cubes.add_box([-5.0, 1.2e+01, -5.0], [1e+01, 6e+00, 1e+01]);
    let _left_arm = mesh.add_or_replace_child(
        torso,
        "left_arm",
        left_arm_cubes,
        PartPose::offset_and_rotation(1.8e+01, -2.1e+01, 0.0, -0.06, 0.0, -0.1),
    );

    let mut right_arm_cubes = CubeListBuilder::create();
    right_arm_cubes = right_arm_cubes.tex_offs(216, 80);
    right_arm_cubes = right_arm_cubes.add_box([-4.8, -2.5, -5.0], [1e+01, 4e+00, 1e+01]);
    right_arm_cubes = right_arm_cubes.tex_offs(0, 32);
    right_arm_cubes = right_arm_cubes.add_box([-4.5, 0.0, -4.5], [9e+00, 2e+01, 9e+00]);
    right_arm_cubes = right_arm_cubes.tex_offs(66, 80);
    right_arm_cubes = right_arm_cubes.add_box([-5.0, 1.1e+01, -5.0], [1e+01, 7e+00, 1e+01]);
    let right_arm = mesh.add_or_replace_child(
        torso,
        "right_arm",
        right_arm_cubes,
        PartPose::offset_and_rotation(-1.8e+01, -2.1e+01, 0.0, -0.24, 0.0, 0.16),
    );

    let mut mace_cubes = CubeListBuilder::create();
    mace_cubes = mace_cubes.tex_offs(90, 97);
    mace_cubes = mace_cubes.add_box([-2.5, -2.5, 4.0], [5e+00, 5e+00, 5e+00]);
    mace_cubes = mace_cubes.tex_offs(0, 0);
    mace_cubes = mace_cubes.add_box([-2.0, -2.0, -2.4e+01], [4e+00, 4e+00, 3e+01]);
    mace_cubes = mace_cubes.tex_offs(110, 97);
    mace_cubes = mace_cubes.add_box([-3.5, -3.5, -2.7e+01], [7e+00, 7e+00, 3e+00]);
    mace_cubes = mace_cubes.tex_offs(72, 32);
    mace_cubes = mace_cubes.add_box([-6.0, -6.0, -3.9e+01], [1e+01, 1e+01, 1e+01]);
    mace_cubes = mace_cubes.tex_offs(120, 32);
    mace_cubes = mace_cubes.add_box([-4.0, -7.0, -3.7e+01], [8e+00, 1e+01, 8e+00]);
    mace_cubes = mace_cubes.tex_offs(106, 80);
    mace_cubes = mace_cubes.add_box([-7.0, -4.0, -3.7e+01], [1e+01, 8e+00, 8e+00]);
    mace_cubes = mace_cubes.tex_offs(130, 97);
    mace_cubes = mace_cubes.add_box([-4.0, -4.0, -4e+01], [8e+00, 8e+00, 2e+00]);
    let _mace = mesh.add_or_replace_child(
        right_arm,
        "mace",
        mace_cubes,
        PartPose::offset_and_rotation(0.0, 1.8e+01, -1.5, -0.12, 0.0, 0.0),
    );

    let mut left_leg_cubes = CubeListBuilder::create();
    left_leg_cubes = left_leg_cubes.tex_offs(116, 62);
    left_leg_cubes = left_leg_cubes.add_box([-4.5, 0.0, -4.5], [9e+00, 9e+00, 9e+00]);
    left_leg_cubes = left_leg_cubes.tex_offs(0, 97);
    left_leg_cubes = left_leg_cubes.add_box([-5.0, 8.0, -5.0], [1e+01, 3e+00, 1e+01]);
    left_leg_cubes = left_leg_cubes.tex_offs(42, 62);
    left_leg_cubes = left_leg_cubes.add_box([-4.5, 1.1e+01, -5.0], [9e+00, 8e+00, 1e+01]);
    let _left_leg = mesh.add_or_replace_child(
        root,
        "left_leg",
        left_leg_cubes,
        PartPose::offset_and_rotation(5.5, 5.0, 0.0, 0.0, 0.0, 0.0),
    );

    let mut right_leg_cubes = CubeListBuilder::create();
    right_leg_cubes = right_leg_cubes.tex_offs(80, 62);
    right_leg_cubes = right_leg_cubes.add_box([-4.5, 0.0, -4.5], [9e+00, 9e+00, 9e+00]);
    right_leg_cubes = right_leg_cubes.tex_offs(0, 97);
    right_leg_cubes = right_leg_cubes.add_box([-5.0, 8.0, -5.0], [1e+01, 3e+00, 1e+01]);
    right_leg_cubes = right_leg_cubes.tex_offs(42, 62);
    right_leg_cubes = right_leg_cubes.add_box([-4.5, 1.1e+01, -5.0], [9e+00, 8e+00, 1e+01]);
    let _right_leg = mesh.add_or_replace_child(
        root,
        "right_leg",
        right_leg_cubes,
        PartPose::offset_and_rotation(-5.5, 5.0, 0.0, 0.0, 0.0, 0.0),
    );

    LayerDefinition::create(mesh, 256, 128)
}

pub fn is_hoglin_sovereign_render(
    cache: &ClientBossRenderer,
    entity: &MobRender<'_>,
) -> bool {
    if entity.kind != "minecraft:piglin_brute" {
        return false;
    }
    cache.states.contains_key(&entity.id)
        || entity
            .custom_name
            .is_some_and(|n| n.contains("Hoglin Sovereign"))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn ease_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t
}

fn animate_model(
    model: &mut ModelPart,
    entity: &MobRender<'_>,
    sync: BossAnimPacket,
) {
    model.reset_all_poses();

    let age = entity.age;
    let walk_pos = entity.walk_position;
    let walk_spd = entity.walk_speed.min(1.0);
    let head_yaw_rad = entity.head_yaw.to_radians();
    let head_pitch_rad = entity.pitch.to_radians();
    let breathe = (age * 0.09).sin();
    let enraged = sync.phase >= 1;

    // Base lumbering walk cycle
    let stride = (walk_pos * 0.55).cos() * 0.72 * walk_spd;
    let stomp_bob = (walk_pos * 1.10).cos().abs() * 1.15 * walk_spd;

    if let Some(leg) = model.get_child_mut("left_leg") {
        leg.offset_rotation([stride, 0.0, 0.0]);
    }
    if let Some(leg) = model.get_child_mut("right_leg") {
        leg.offset_rotation([-stride, 0.0, 0.0]);
    }

    let action = BossAction::from_u8(sync.action);
    let max_t = f32::from(sync.action_max.max(1));
    let raw_t = ((f32::from(sync.action_tick) + entity.partial) / max_t).clamp(0.0, 1.0);

    let mut torso_rot = [
        0.04 * breathe + 0.08 * walk_spd + if enraged { 0.06 } else { 0.0 },
        (walk_pos * 0.55).sin() * 0.08 * walk_spd,
        (walk_pos * 0.55).cos() * 0.05 * walk_spd,
    ];
    let mut torso_pos = [0.0, -stomp_bob, 0.0];
    let mut head_rot = [
        head_pitch_rad * 0.6 + 0.04 * breathe,
        head_yaw_rad * 0.65,
        0.0,
    ];
    let mut r_arm_rot = [-stride * 0.45 + 0.05 * breathe, 0.0, 0.04 * breathe];
    let mut l_arm_rot = [stride * 0.65 - 0.05 * breathe, 0.0, -0.04 * breathe];
    let mut mace_rot = [0.04 * breathe, 0.0, 0.0];

    match action {
        BossAction::Idle => {}
        BossAction::OverheadSlam => {
            // 0.0..0.55 windup overhead -> 0.55..0.78 violent slam -> 0.78..1.0 recover
            if raw_t < 0.55 {
                let p = ease_out(raw_t / 0.55);
                torso_rot[0] += lerp(0.0, -0.22, p);
                torso_pos[1] += lerp(0.0, -1.5, p);
                head_rot[0] += lerp(0.0, -0.35, p);
                r_arm_rot[0] = lerp(r_arm_rot[0], -2.05, p);
                r_arm_rot[1] = lerp(0.0, -0.15, p);
                r_arm_rot[2] = lerp(0.0, 0.20, p);
                l_arm_rot[0] = lerp(l_arm_rot[0], -1.10, p);
                l_arm_rot[2] = lerp(0.0, -0.35, p);
            } else if raw_t < 0.78 {
                let p = ease_in((raw_t - 0.55) / 0.23);
                torso_rot[0] += lerp(-0.22, 0.34, p);
                torso_pos[1] += lerp(-1.5, 1.8, p);
                head_rot[0] += lerp(-0.35, 0.12, p);
                r_arm_rot[0] = lerp(-2.05, 0.42, p);
                r_arm_rot[2] = lerp(0.20, -0.08, p);
                l_arm_rot[0] = lerp(-1.10, 0.25, p);
                mace_rot[0] = lerp(0.0, 0.18, p);
            } else {
                let p = ease_out((raw_t - 0.78) / 0.22);
                torso_rot[0] += lerp(0.34, 0.0, p);
                torso_pos[1] += lerp(1.8, 0.0, p);
                r_arm_rot[0] = lerp(0.42, 0.0, p);
                mace_rot[0] = lerp(0.18, 0.0, p);
            }
        }
        BossAction::SweepCleave => {
            if raw_t < 0.45 {
                let p = ease_out(raw_t / 0.45);
                torso_rot[1] += lerp(0.0, -0.52, p);
                r_arm_rot = [
                    lerp(r_arm_rot[0], -0.65, p),
                    lerp(0.0, -0.85, p),
                    lerp(0.0, -0.95, p),
                ];
                l_arm_rot[0] = lerp(l_arm_rot[0], 0.35, p);
            } else if raw_t < 0.75 {
                let p = ease_in((raw_t - 0.45) / 0.30);
                torso_rot[1] += lerp(-0.52, 0.65, p);
                r_arm_rot = [
                    lerp(-0.65, -0.35, p),
                    lerp(-0.85, 0.95, p),
                    lerp(-0.95, 0.30, p),
                ];
                mace_rot[1] = lerp(0.0, 0.40, p);
            } else {
                let p = ease_out((raw_t - 0.75) / 0.25);
                torso_rot[1] += lerp(0.65, 0.0, p);
                r_arm_rot[1] = lerp(0.95, 0.0, p);
                r_arm_rot[2] = lerp(0.30, 0.0, p);
            }
        }
        BossAction::TuskCharge => {
            // Lean forward while raising the snout so the upward tusks aim straight at the target!
            let p = if raw_t < 0.25 {
                ease_out(raw_t / 0.25)
            } else if raw_t > 0.85 {
                1.0 - ease_out((raw_t - 0.85) / 0.15)
            } else {
                1.0
            };
            torso_rot[0] += 0.30 * p;
            head_rot[0] -= 0.24 * p;
            head_rot[2] += (age * 0.9).sin() * 0.10 * p;
            r_arm_rot[0] = lerp(r_arm_rot[0], 0.48, p);
            l_arm_rot[0] = lerp(l_arm_rot[0], 0.40, p);
            mace_rot[0] = lerp(0.0, 0.20, p);
        }
        BossAction::SeismicLeap => {
            if raw_t < 0.25 {
                let p = ease_out(raw_t / 0.25);
                torso_rot[0] += 0.28 * p;
                torso_pos[1] += 2.5 * p;
                r_arm_rot[0] = lerp(r_arm_rot[0], -1.65, p);
                l_arm_rot[0] = lerp(l_arm_rot[0], -1.25, p);
            } else if raw_t < 0.65 {
                let p = (raw_t - 0.25) / 0.40;
                torso_rot[0] += lerp(0.28, -0.15, p);
                r_arm_rot[0] = lerp(-1.65, -2.25, p);
                l_arm_rot[0] = lerp(-1.25, -1.80, p);
            } else if raw_t < 0.85 {
                let p = ease_in((raw_t - 0.65) / 0.20);
                torso_rot[0] += lerp(-0.15, 0.55, p);
                torso_pos[1] += lerp(0.0, 2.5, p);
                r_arm_rot[0] = lerp(-2.25, 0.85, p);
                l_arm_rot[0] = lerp(-1.80, 0.50, p);
                mace_rot[0] = lerp(0.0, 0.30, p);
            } else {
                let p = ease_out((raw_t - 0.85) / 0.15);
                torso_rot[0] += lerp(0.55, 0.0, p);
                torso_pos[1] += lerp(2.5, 0.0, p);
                r_arm_rot[0] = lerp(0.85, 0.0, p);
            }
        }
        BossAction::PhaseRoar => {
            let roar_envelope = (raw_t * PI).sin();
            torso_rot[0] -= 0.42 * roar_envelope;
            head_rot[0] -= 0.52 * roar_envelope;
            r_arm_rot = [
                -1.65 * roar_envelope,
                0.0,
                -0.65 * roar_envelope,
            ];
            l_arm_rot = [
                -1.45 * roar_envelope,
                0.0,
                0.65 * roar_envelope,
            ];
        }
    }

    if let Some(torso) = model.get_child_mut("torso") {
        torso.offset_pos(torso_pos);
        torso.offset_rotation(torso_rot);

        if let Some(head) = torso.get_child_mut("head") {
            head.offset_rotation(head_rot);
            let ear_flap = (age * 0.18).sin() * 0.08 + walk_spd * (walk_pos * 0.55).sin() * 0.14;
            if let Some(ear) = head.get_child_mut("left_ear") {
                ear.offset_rotation([0.0, 0.0, ear_flap]);
            }
            if let Some(ear) = head.get_child_mut("right_ear") {
                ear.offset_rotation([0.0, 0.0, -ear_flap]);
            }
        }
        if let Some(r_arm) = torso.get_child_mut("right_arm") {
            r_arm.offset_rotation(r_arm_rot);
            if let Some(mace) = r_arm.get_child_mut("mace") {
                mace.offset_rotation(mace_rot);
            }
        }
        if let Some(l_arm) = torso.get_child_mut("left_arm") {
            l_arm.offset_rotation(l_arm_rot);
        }
    }
}

pub fn handle_render_living_pre(
    renderer: &mut ClientBossRenderer,
    host: &dyn ClientHost,
    event: &mut RenderLivingPreEvent<'_>,
) {
    if !is_hoglin_sovereign_render(renderer, event.entity) {
        return;
    }
    let sync = renderer
        .states
        .get(&event.entity.id)
        .copied()
        .unwrap_or_else(|| {
            let mut pkt = BossAnimPacket {
                entity_id: event.entity.id as i32,
                ..Default::default()
            };
            if event
                .entity
                .custom_name
                .is_some_and(|n| n.contains("ENRAGED") || n.contains("Enraged"))
            {
                pkt.phase = 1;
            }
            pkt
        });

    let Some(model) = renderer.ensure_baked(host) else {
        return;
    };

    // Hide all vanilla Piglin Brute root parts cleanly while keeping shadow, nameplate, fire & glowing outline.
    for part in ["head", "body", "left_arm", "right_arm", "left_leg", "right_leg"] {
        let _ = event.hidden.hide_named(part);
    }

    animate_model(model, event.entity, sync);

    // Handle vanilla 20-tick death tip-over animation around local X/Z in entity space
    if event.entity.death_time > 0 {
        let progress = ((event.entity.death_time as f32 + event.entity.partial) / 20.0)
            .clamp(0.0, 1.0)
            .sqrt();
        event
            .draw
            .rotate_about([0.0, 0.0, 1.0], progress * 90.0_f32.to_radians(), [0.0; 3]);
    }

    event.draw.scale([1.0, -1.0, -1.0]);
    event.draw.translate([0.0, -1.501, 0.0]);

    let sprite = if sync.phase >= 1 {
        BOSS_SPRITE_PHASE2
    } else {
        BOSS_SPRITE_PHASE1
    };
    let tint = if event.entity.hurt_time > 0 {
        0xFF7878
    } else {
        0xFFFFFF
    };

    let _ = event.draw.model_part(model, sprite, tint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_bakes_all_bones_and_textures_fit_runtime_sprite_limits() {
        const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        assert!(BOSS_PNG_PHASE1.starts_with(&PNG_MAGIC));
        assert!(BOSS_PNG_PHASE2.starts_with(&PNG_MAGIC));
        assert!(BOSS_PNG_PHASE1.len() < 256 * 1024);
        assert!(BOSS_PNG_PHASE2.len() < 256 * 1024);

        let mut model = create_body_layer().bake_root();
        let torso = model.get_child_mut("torso").expect("torso bone");
        assert!(torso.get_child("chest").is_none()); // chest is a box in torso
        assert!(!torso.polygons.is_empty());
        let head = torso.get_child_mut("head").expect("head bone");
        assert!(head.get_child("left_ear").is_some());
        assert!(head.get_child("right_ear").is_some());
        assert!(head.get_child("left_tusk").is_some());
        assert!(head.get_child("right_tusk").is_some());
        let r_arm = torso.get_child_mut("right_arm").expect("right_arm bone");
        assert!(r_arm.get_child("mace").is_some());
        assert!(torso.get_child("left_arm").is_some());
        assert!(model.get_child("left_leg").is_some());
        assert!(model.get_child("right_leg").is_some());
    }
}
