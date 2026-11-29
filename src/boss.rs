use crate::atmosphere::ParticlePalette;
use crate::boss_model::{BossAction, BossAnimPacket};
use crate::state::RiftState;
use crate::types::{horiz_dist_sq, strip_ns, OVERWORLD, OVERWORLD_MAX_Y, OVERWORLD_MIN_Y};
use mod_api::{
    BossBarColor, BossBarOverlay, BossBarRef, Compound, EntityRef, GoalSpec, Identifier, ItemStack,
    LevelRef, MobFilter, ParticleOptions, PlayerRef, ServerHost, SoundSource, Tag, Text, ToClient,
};
use std::collections::HashSet;

pub const BOSS_MAX_HEALTH: f64 = 320.0;
pub const BOSS_PHASE2_FRACTION: f32 = 0.5;
pub const BOSS_HITBOX_WIDTH: f32 = 1.85;
pub const BOSS_HITBOX_HEIGHT: f32 = 3.38;
pub const BOSS_EYE_HEIGHT: f32 = 2.75;

const GUARD_TETHER_RADIUS: i32 = 28;
const GUARD_HARD_LEASH_SQ: f64 = 42.0 * 42.0;

#[derive(Clone, Debug)]
pub struct BossRuntime {
    pub rift_id: u64,
    pub anchor: [i32; 3],
    pub phase: u8,
    pub roar_ticks: u8,
    pub reinforcements_spawned: u8,
    pub action: BossAction,
    pub action_tick: u8,
    pub action_max: u8,
    pub skill_cooldown: i32,
    pub slam_cooldown: i32,
    pub leap_cooldown: i32,
    pub reinforce_cooldown: i32,
    pub next_skill_idx: u8,
    pub charge_dir: [f64; 3],
    pub boss_bar: Option<BossBarRef>,
}

impl BossRuntime {
    pub fn new(rift_id: u64, anchor: [i32; 3]) -> Self {
        Self {
            rift_id,
            anchor,
            phase: 0,
            roar_ticks: 0,
            reinforcements_spawned: 0,
            action: BossAction::Idle,
            action_tick: 0,
            action_max: 1,
            skill_cooldown: 35,
            slam_cooldown: 55,
            leap_cooldown: 80,
            reinforce_cooldown: 360,
            next_skill_idx: 0,
            charge_dir: [0.0, 0.0, 1.0],
            boss_bar: None,
        }
    }

    pub fn should_enter_phase2(&self, health: f32, max_health: f32) -> bool {
        self.phase == 0 && max_health > 0.0 && health > 0.0 && health <= max_health * BOSS_PHASE2_FRACTION
    }
}

pub fn is_hoglin_sovereign_tags(tags: &[String]) -> bool {
    tags.iter()
        .any(|t| t == "rift_bleed:sovereign" || t == "rift_bleed:hoglin_sovereign")
}

#[cfg(test)]
pub fn is_sovereign_entity(kind: &str, tags: &[String]) -> bool {
    let short = strip_ns(kind);
    short == "wither" || (short == "piglin_brute" && is_hoglin_sovereign_tags(tags))
}

fn bar_id_for_rift(rift_id: u64) -> String {
    format!("rift_bleed:sovereign_{rift_id}")
}

fn phase_title(rift_id: u64, phase: u8) -> Text {
    if phase >= 1 {
        Text::literal(format!("Enraged Hoglin Sovereign · Rift #{rift_id}"))
    } else {
        Text::literal(format!("Hoglin Sovereign · Rift #{rift_id}"))
    }
}

fn ensure_boss_bar(host: &mut dyn ServerHost, rift_id: u64, phase: u8) -> Option<BossBarRef> {
    let id = bar_id_for_rift(rift_id);
    let existing = host.boss_bar(&id);
    let bar = if let Some(b) = existing {
        Some(b)
    } else {
        host.create_boss_bar(&id, phase_title(rift_id, phase))
            .ok()
            .flatten()
    }?;
    let _ = bar.set_name(host, phase_title(rift_id, phase));
    let _ = bar.set_color(
        host,
        if phase >= 1 {
            BossBarColor::Red
        } else {
            BossBarColor::Purple
        },
    );
    let _ = bar.set_overlay(host, BossBarOverlay::Notched10);
    let _ = bar.set_darken_screen(host, phase >= 1);
    let _ = bar.set_visible(host, true);
    Some(bar)
}

pub fn remove_boss_bar_for_rift(host: &mut dyn ServerHost, state: &mut RiftState, rift_id: u64) {
    let id = bar_id_for_rift(rift_id);
    if let Some(bar) = host.boss_bar(&id) {
        let _ = bar.remove(host);
    }
    state
        .active_boss_states
        .retain(|_, b| b.rift_id != rift_id);
}

pub fn spawn_hoglin_sovereign(
    host: &mut dyn ServerHost,
    state: &mut RiftState,
    rift_id: u64,
    center: [i32; 3],
    floor_y: i32,
) -> Option<u128> {
    let mut nbt = Compound::new();
    nbt.insert("PersistenceRequired".into(), Tag::Byte(1));
    nbt.insert("IsImmuneToZombification".into(), Tag::Byte(1));
    nbt.insert("CannotBeHunted".into(), Tag::Byte(1));

    let anchor_y = (floor_y + 1).clamp(OVERWORLD_MIN_Y + 2, OVERWORLD_MAX_Y - 10);
    let spawn_pos = [
        f64::from(center[0]) + 0.5,
        f64::from(anchor_y),
        f64::from(center[2]) + 2.5,
    ];
    let boss_id = host.summon(OVERWORLD, "minecraft:piglin_brute", spawn_pos, nbt)?;
    state.known_nether_mobs.insert(boss_id);
    state.known_sovereigns.insert(boss_id);
    state.zombification_immune_mobs.insert(boss_id);

    let mut boss_uuid = None;
    if let Some(ent) = host.entity(boss_id) {
        let _ = ent.add_tag(host, "rift_bleed:sovereign");
        let _ = ent.add_tag(host, "rift_bleed:hoglin_sovereign");
        let _ = ent.add_tag(host, "rift_bleed:nether_ally");
        let _ = ent.add_tag(host, &format!("rift_bleed:rift_{rift_id}"));
        let _ = ent.set_custom_name(
            host,
            Some(Text::literal(format!("Rift #{rift_id} Hoglin Sovereign"))),
        );
        boss_uuid = ent.uuid(host);

        if let Some(living) = host.living(ent) {
            let _ = living.set_attribute_base(host, "minecraft:max_health", BOSS_MAX_HEALTH);
            let _ = living.set_health(host, BOSS_MAX_HEALTH as f32);
            let _ = living.set_attribute_base(host, "minecraft:attack_damage", 11.0);
            let _ = living.set_attribute_base(host, "minecraft:armor", 8.0);
            let _ = living.set_attribute_base(host, "minecraft:armor_toughness", 4.0);
            let _ = living.set_attribute_base(host, "minecraft:knockback_resistance", 0.85);
            let _ = living.set_attribute_base(host, "minecraft:movement_speed", 0.31);
            let _ = living.set_attribute_base(host, "minecraft:follow_range", 42.0);
            let _ = living.set_attribute_base(host, "minecraft:step_height", 1.25);
            let _ = living.set_attribute_base(host, "minecraft:entity_interaction_range", 4.2);
        }

        if let Some(mob) = host.mob(ent) {
            let _ = mob.restrict_to(host, [center[0], anchor_y, center[2]], GUARD_TETHER_RADIUS);
            let _ = mob.remove_target_goal(host, "nearest_target");
            let _ = mob.remove_target_goal(host, "hurt_by_target");
            let _ = mob.add_target_goal(
                host,
                2,
                &GoalSpec::NearestTarget {
                    prey: MobFilter::Player,
                    must_see: false,
                    must_reach: false,
                    interval: 10,
                },
            );
        }
    }

    let mut runtime = BossRuntime::new(rift_id, [center[0], anchor_y, center[2]]);
    runtime.boss_bar = ensure_boss_bar(host, rift_id, 0);
    state.active_boss_states.insert(boss_id, runtime);
    boss_uuid
}

fn push_player(
    host: &mut dyn ServerHost,
    player_ent: EntityRef,
    dv: [f64; 3],
) {
    if let Some(uuid) = player_ent.uuid(host)
        && let Some(player) = host.player(uuid)
    {
        let _ = player.set_velocity(host, dv);
    }
}

fn damage_players_in_radius(
    host: &mut dyn ServerHost,
    _level: LevelRef,
    boss_ent: EntityRef,
    center: [f64; 3],
    radius: f64,
    damage: f32,
    h_knock: f64,
    v_knock: f64,
    ignite_ticks: i32,
) -> usize {
    let mut hits = 0usize;
    let r2 = radius * radius;
    let mut targets = Vec::new();
    for player in host.players().server_players() {
        let pent = player.entity();
        if !player
            .dimension(host)
            .is_some_and(|d| d.to_string() == OVERWORLD)
        {
            continue;
        }
        let Some(pos) = pent.position(host) else {
            continue;
        };
        let dx = pos[0] - center[0];
        let dy = pos[1] - center[1];
        let dz = pos[2] - center[2];
        if dx * dx + dz * dz <= r2 && dy.abs() <= 4.5 {
            targets.push((pent, dx, dz));
        }
    }
    for (pent, dx, dz) in targets {
        let ok = pent
            .hurt(host, "minecraft:mob_attack", damage, Some(boss_ent), Some(boss_ent))
            .unwrap_or(false);
        if ok {
            hits += 1;
            let d = (dx * dx + dz * dz).sqrt().max(0.25);
            push_player(host, pent, [(dx / d) * h_knock, v_knock, (dz / d) * h_knock]);
            if ignite_ticks > 0 {
                let _ = pent.set_remaining_fire_ticks(host, ignite_ticks);
            }
        }
    }
    hits
}

fn emit_ring_particles(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pal: Option<&ParticlePalette>,
    origin: [f64; 3],
    radius: f64,
    enraged: bool,
) {
    let Some(pal) = pal else {
        return;
    };
    let steps = 16;
    for i in 0..steps {
        let ang = (i as f64 / steps as f64) * std::f64::consts::TAU;
        let px = origin[0] + ang.cos() * radius;
        let pz = origin[2] + ang.sin() * radius;
        let key = if enraged {
            if i % 2 == 0 { pal.flame } else { pal.crimson_spore }
        } else {
            if i % 2 == 0 { pal.large_smoke } else { pal.ash }
        };
        let _ = level.send_particles(
            host,
            &ParticleOptions::simple(key),
            None,
            [px, origin[1] + 0.35, pz],
            [0.25, 0.25, 0.25],
            0.05,
            3,
        );
    }
}

fn summon_phase2_reinforcements(
    host: &mut dyn ServerHost,
    state: &mut RiftState,
    rift_id: u64,
    pos: [f64; 3],
    count: u8,
) {
    let base_y = pos[1];
    let defs = [
        ("minecraft:hoglin", [4.0, 0.5, -3.0]),
        ("minecraft:hoglin", [-4.0, 0.5, 3.0]),
        ("minecraft:piglin_brute", [0.0, 0.5, 5.0]),
    ];
    for &(kind, off) in defs.iter().take(count as usize) {
        let mut nbt = Compound::new();
        nbt.insert("PersistenceRequired".into(), Tag::Byte(1));
        nbt.insert("IsImmuneToZombification".into(), Tag::Byte(1));
        let sp = [pos[0] + off[0], base_y + off[1], pos[2] + off[2]];
        if let Some(id) = host.summon(OVERWORLD, kind, sp, nbt) {
            state.known_nether_mobs.insert(id);
            state.citadel_guards.insert(id);
            state.zombification_immune_mobs.insert(id);
            if let Some(ent) = host.entity(id) {
                let _ = ent.add_tag(host, "rift_bleed:nether_ally");
                let _ = ent.add_tag(host, "rift_bleed:citadel_guard");
                let _ = ent.add_tag(host, &format!("rift_bleed:rift_{rift_id}"));
                let _ = ent.set_custom_name(
                    host,
                    Some(Text::literal("Sovereign's Crimson Guard")),
                );
            }
        }
    }
}

pub fn tick_bosses(
    host: &mut dyn ServerHost,
    level: LevelRef,
    state: &mut RiftState,
    pal: Option<&ParticlePalette>,
    anim_payload: Option<&ToClient<BossAnimPacket>>,
) {
    if state.citadels.is_empty() && state.active_boss_states.is_empty() {
        return;
    }

    let Some(ents) = level.all_entities(host) else {
        return;
    };

    // Collect live Piglin Brute Sovereigns + player list once per tick
    let mut live_bosses: Vec<(EntityRef, u32, [f64; 3], u64)> = Vec::new();
    let mut ow_players: Vec<(PlayerRef, EntityRef, [f64; 3])> = Vec::new();
    for player in host.players().server_players() {
        if player
            .dimension(host)
            .is_some_and(|d| d.to_string() == OVERWORLD)
        {
            let pent = player.entity();
            if let Some(ppos) = pent.position(host) {
                ow_players.push((player, pent, ppos));
            }
        }
    }

    let mut legacy_withers: Vec<(EntityRef, [f64; 3], Option<u128>, Vec<String>)> = Vec::new();

    for ent in ents {
        let Some(kind) = ent.kind(host).map(|k| k.id(host)) else {
            continue;
        };
        let short = strip_ns(&kind);
        if short == "wither" {
            let Some(pos) = ent.position(host) else {
                continue;
            };
            let tags = ent.tags(host).unwrap_or_default();
            let w_uuid = ent.uuid(host);
            let bp = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
            let is_rift_wither = tags
                .iter()
                .any(|t| t == "rift_bleed:sovereign" || t.starts_with("rift_bleed:rift_"))
                || (w_uuid.is_some() && state.rifts.iter().any(|r| r.boss_uuid == w_uuid))
                || state.citadels.iter().any(|c| horiz_dist_sq(*c, bp) <= 64 * 64)
                || state.rifts.iter().any(|r| {
                    r.citadel_spawned && !r.pacified && horiz_dist_sq(r.center, bp) <= 64 * 64
                });
            if is_rift_wither {
                legacy_withers.push((ent, pos, w_uuid, tags));
            }
            continue;
        }
        if short != "piglin_brute" {
            continue;
        }
        let tags = ent.tags(host).unwrap_or_default();
        if !is_hoglin_sovereign_tags(&tags) {
            continue;
        }
        let Some(pos) = ent.position(host) else {
            continue;
        };
        let rift_id = tags
            .iter()
            .find_map(|t| t.strip_prefix("rift_bleed:rift_")?.parse::<u64>().ok())
            .unwrap_or(1);
        live_bosses.push((ent, ent.id(), pos, rift_id));
    }

    // Migrate any legacy Wither Sovereign in existing saves immediately into the custom Hoglin Sovereign!
    for (w_ent, w_pos, w_uuid, w_tags) in legacy_withers {
        let bp = [
            w_pos[0].floor() as i32,
            w_pos[1].floor() as i32,
            w_pos[2].floor() as i32,
        ];
        let hp_ratio = host
            .living(w_ent)
            .and_then(|l| {
                let h = l.health(host)?;
                let m = l.max_health(host)?.max(1.0);
                Some((h / m).clamp(0.15, 1.0))
            })
            .unwrap_or(1.0);
        let rift_id = w_tags
            .iter()
            .find_map(|t| t.strip_prefix("rift_bleed:rift_")?.parse::<u64>().ok())
            .or_else(|| {
                w_uuid.and_then(|u| {
                    state
                        .rifts
                        .iter()
                        .find(|r| r.boss_uuid == Some(u))
                        .map(|r| r.id)
                })
            })
            .or_else(|| {
                state
                    .rifts
                    .iter()
                    .filter(|r| !r.pacified)
                    .min_by_key(|r| horiz_dist_sq(r.center, bp))
                    .map(|r| r.id)
            })
            .unwrap_or(1);

        state.known_sovereigns.remove(&w_ent.id());
        let _ = w_ent.discard(host);

        let rift_pacified = state
            .rifts
            .iter()
            .find(|r| r.id == rift_id)
            .is_some_and(|r| r.pacified);
        if !rift_pacified && !live_bosses.iter().any(|b| b.3 == rift_id) {
            let rift_center = state
                .rifts
                .iter()
                .find(|r| r.id == rift_id)
                .map(|r| r.center)
                .unwrap_or(bp);
            let citadel_site = state
                .citadels
                .iter()
                .copied()
                .min_by_key(|c| horiz_dist_sq(*c, rift_center))
                .filter(|c| horiz_dist_sq(*c, rift_center) <= 48 * 48)
                .unwrap_or(rift_center);
            if let Some(new_uuid) = spawn_hoglin_sovereign(
                host,
                state,
                rift_id,
                citadel_site,
                citadel_site[1],
            ) {
                if let Some(r) = state.rifts.iter_mut().find(|r| r.id == rift_id) {
                    r.boss_uuid = Some(new_uuid);
                }
                if let Some((&new_bid, _)) = state
                    .active_boss_states
                    .iter()
                    .find(|(_, rt)| rt.rift_id == rift_id)
                    && let Some(new_ent) = host.entity(new_bid)
                {
                    if hp_ratio < 0.995
                        && let Some(living) = host.living(new_ent)
                    {
                        let _ = living.set_health(
                            host,
                            ((BOSS_MAX_HEALTH as f32) * hp_ratio).max(20.0),
                        );
                    }
                    if let Some(npos) = new_ent.position(host) {
                        live_bosses.push((new_ent, new_bid, npos, rift_id));
                    }
                }
                state.dirty = true;
            }
        }
    }

    // Ensure any unpacified Citadel whose boss_uuid was never recorded spawns its Hoglin Sovereign once loaded.
    if state.tick % 40 == 12 {
        let missing_rifts: Vec<(u64, [i32; 3])> = state
            .rifts
            .iter()
            .filter(|r| {
                r.citadel_spawned
                    && !r.pacified
                    && !r.regressing
                    && r.boss_uuid.is_none()
                    && !live_bosses.iter().any(|b| b.3 == r.id)
            })
            .map(|r| (r.id, r.center))
            .collect();
        for (rift_id, r_center) in missing_rifts {
            let citadel_site = state
                .citadels
                .iter()
                .copied()
                .min_by_key(|c| horiz_dist_sq(*c, r_center))
                .filter(|c| horiz_dist_sq(*c, r_center) <= 48 * 48)
                .unwrap_or(r_center);
            if level.is_loaded(host, citadel_site)
                && let Some(new_uuid) = spawn_hoglin_sovereign(
                    host,
                    state,
                    rift_id,
                    citadel_site,
                    citadel_site[1],
                )
            {
                if let Some(r) = state.rifts.iter_mut().find(|r| r.id == rift_id) {
                    r.boss_uuid = Some(new_uuid);
                }
                state.dirty = true;
            }
        }
    }

    let live_ids: HashSet<u32> = live_bosses.iter().map(|b| b.1).collect();
    state.active_boss_states.retain(|id, runtime| {
        if live_ids.contains(id) {
            true
        } else {
            let _ = runtime.boss_bar.map(|b| b.remove(host));
            false
        }
    });

    if live_bosses.is_empty() {
        return;
    }

    let mut payloads_to_send: Vec<(PlayerRef, BossAnimPacket)> = Vec::new();
    let mut spawn_requests: Vec<(u64, [f64; 3], u8)> = Vec::new();

    for (ent, bid, bpos, rift_id) in live_bosses {
        state.known_nether_mobs.insert(bid);
        state.known_sovereigns.insert(bid);

        let anchor = state
            .rifts
            .iter()
            .find(|r| r.id == rift_id)
            .and_then(|r| {
                state
                    .citadels
                    .iter()
                    .copied()
                    .min_by_key(|c| horiz_dist_sq(*c, r.center))
                    .or(Some(r.center))
            })
            .unwrap_or([bpos[0] as i32, bpos[1] as i32, bpos[2] as i32]);

        let (health, max_health) = if let Some(living) = host.living(ent) {
            (
                living.health(host).unwrap_or(BOSS_MAX_HEALTH as f32),
                living.max_health(host).unwrap_or(BOSS_MAX_HEALTH as f32),
            )
        } else {
            (BOSS_MAX_HEALTH as f32, BOSS_MAX_HEALTH as f32)
        };

        let mut rt = state
            .active_boss_states
            .remove(&bid)
            .unwrap_or_else(|| BossRuntime::new(rift_id, [anchor[0], anchor[1] + 1, anchor[2]]));
        rt.anchor = [anchor[0], anchor[1] + 1, anchor[2]];

        // Trigger Phase 2 transformation at <= 50% HP
        if rt.should_enter_phase2(health, max_health) {
            rt.phase = 1;
            rt.roar_ticks = 28;
            rt.action = BossAction::PhaseRoar;
            rt.action_tick = 0;
            rt.action_max = 28;
            rt.skill_cooldown = 28;
            rt.slam_cooldown = 36;
            rt.leap_cooldown = 42;

            let _ = ent.set_custom_name(
                host,
                Some(Text::literal(format!("Rift #{rift_id} Hoglin Sovereign [ENRAGED]"))),
            );
            if let Some(living) = host.living(ent) {
                let _ = living.set_attribute_base(host, "minecraft:movement_speed", 0.38);
                let _ = living.set_attribute_base(host, "minecraft:attack_damage", 15.0);
                let _ = living.set_attribute_base(host, "minecraft:armor", 12.0);
            }

            let _ = level.play_sound(
                host,
                "minecraft:entity.ravager.roar",
                bpos,
                SoundSource::Hostile,
                1.8,
                0.75,
            );
            let _ = level.play_sound(
                host,
                "minecraft:entity.hoglin.angry",
                bpos,
                SoundSource::Hostile,
                1.8,
                0.65,
            );
            emit_ring_particles(host, level, pal, bpos, 3.0, true);
            emit_ring_particles(host, level, pal, bpos, 5.0, true);
            damage_players_in_radius(host, level, ent, bpos, 6.0, 8.0, 1.35, 0.55, 60);

            if rt.reinforcements_spawned == 0 {
                rt.reinforcements_spawned = 1;
                spawn_requests.push((rift_id, bpos, 3));
            }

            let msg = format!(
                "[Rift Bleed] The Hoglin Sovereign of Rift #{} shatters its restraints — MOLTEN PHASE 2!",
                rift_id
            );
            for (p, _, ppos) in &ow_players {
                if horiz_dist_sq(
                    [ppos[0] as i32, ppos[1] as i32, ppos[2] as i32],
                    rt.anchor,
                ) <= 96 * 96
                {
                    let _ = p.tell(host, Text::literal(msg.clone()));
                }
            }
        }

        // Update BossBar & nearby player viewers
        let bar = rt
            .boss_bar
            .filter(|b| b.id(host).is_some())
            .or_else(|| ensure_boss_bar(host, rift_id, rt.phase));
        if let Some(b) = bar {
            let _ = b.set_name(host, phase_title(rift_id, rt.phase));
            let _ = b.set_color(
                host,
                if rt.phase >= 1 {
                    BossBarColor::Red
                } else {
                    BossBarColor::Purple
                },
            );
            let _ = b.set_darken_screen(host, rt.phase >= 1);
            let max_i = (max_health.round() as i32).max(1);
            let val_i = (health.round() as i32).clamp(0, max_i);
            let _ = b.set_max(host, max_i);
            let _ = b.set_value(host, val_i);
            for (player, _, ppos) in &ow_players {
                let d2 = (ppos[0] - bpos[0]).powi(2) + (ppos[2] - bpos[2]).powi(2);
                if d2 <= 72.0 * 72.0 {
                    let _ = b.add_player(host, *player);
                } else if d2 > 84.0 * 84.0 {
                    let _ = b.remove_player(host, *player);
                }
            }
        }
        rt.boss_bar = bar;

        // Tether boss to Citadel courtyard so it stays near the Corruption Portal
        let anchor_f = [
            f64::from(rt.anchor[0]) + 0.5,
            f64::from(rt.anchor[1]),
            f64::from(rt.anchor[2]) + 0.5,
        ];
        let dx_a = bpos[0] - anchor_f[0];
        let dy_a = bpos[1] - anchor_f[1];
        let dz_a = bpos[2] - anchor_f[2];
        let hd2_a = dx_a * dx_a + dz_a * dz_a;
        if hd2_a > GUARD_HARD_LEASH_SQ || dy_a > 24.0 || dy_a < -14.0 {
            let _ = ent.set_velocity(host, [0.0, 0.0, 0.0]);
            let _ = ent.teleport_to(host, anchor_f, None);
        } else if let Some(mob) = host.mob(ent) {
            let _ = mob.restrict_to(host, rt.anchor, GUARD_TETHER_RADIUS);
        }

        // Ambient Phase 2 cinder trail
        if rt.phase >= 1 && (state.tick + u64::from(bid)) % 5 == 0
            && let Some(pal_ref) = pal
        {
            let _ = level.send_particles(
                host,
                &ParticleOptions::simple(pal_ref.flame),
                None,
                [bpos[0], bpos[1] + 1.8, bpos[2]],
                [0.9, 1.0, 0.9],
                0.02,
                3,
            );
        }

        // Nearest player target for boss combat skills
        let nearest = ow_players
            .iter()
            .filter_map(|(_, _, ppos)| {
                let d2 = (ppos[0] - bpos[0]).powi(2) + (ppos[2] - bpos[2]).powi(2);
                if d2 <= 36.0 * 36.0 && (ppos[1] - bpos[1]).abs() <= 14.0 {
                    Some((d2.sqrt(), *ppos))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));

        // Cooldowns tick down
        rt.skill_cooldown = (rt.skill_cooldown - 1).max(0);
        rt.slam_cooldown = (rt.slam_cooldown - 1).max(0);
        rt.leap_cooldown = (rt.leap_cooldown - 1).max(0);
        if rt.roar_ticks > 0 {
            rt.roar_ticks -= 1;
        }
        if rt.phase >= 1 && rt.reinforcements_spawned == 1 {
            rt.reinforce_cooldown = (rt.reinforce_cooldown - 1).max(0);
            if rt.reinforce_cooldown == 0 && state.citadel_guards.len() < 4 && nearest.is_some() {
                rt.reinforcements_spawned = 2;
                spawn_requests.push((rift_id, bpos, 2));
            }
        }

        // Progress ongoing combat animation/skill or pick next skill
        if rt.action != BossAction::Idle {
            rt.action_tick = rt.action_tick.saturating_add(1);
            match rt.action {
                BossAction::OverheadSlam => {
                    if rt.action_tick == 1 {
                        let _ = level.play_sound(
                            host,
                            "minecraft:entity.hoglin.angry",
                            bpos,
                            SoundSource::Hostile,
                            1.4,
                            0.62,
                        );
                    }
                    let impact_tick = if rt.phase >= 1 { 12 } else { 13 };
                    if rt.action_tick == impact_tick {
                        let rad = if rt.phase >= 1 { 5.2 } else { 4.2 };
                        let dmg = if rt.phase >= 1 { 16.0 } else { 13.5 };
                        let _ = level.play_sound(
                            host,
                            "minecraft:item.mace.smash_ground_heavy",
                            bpos,
                            SoundSource::Hostile,
                            1.8,
                            if rt.phase >= 1 { 0.85 } else { 0.95 },
                        );
                        emit_ring_particles(host, level, pal, bpos, rad * 0.65, rt.phase >= 1);
                        emit_ring_particles(host, level, pal, bpos, rad, rt.phase >= 1);
                        damage_players_in_radius(
                            host,
                            level,
                            ent,
                            bpos,
                            rad,
                            dmg,
                            1.15,
                            0.62,
                            if rt.phase >= 1 { 80 } else { 0 },
                        );
                    }
                }
                BossAction::SweepCleave => {
                    if rt.action_tick == 8 {
                        let _ = level.play_sound(
                            host,
                            "minecraft:entity.iron_golem.attack",
                            bpos,
                            SoundSource::Hostile,
                            1.4,
                            0.72,
                        );
                        emit_ring_particles(host, level, pal, bpos, 3.6, rt.phase >= 1);
                        damage_players_in_radius(
                            host,
                            level,
                            ent,
                            bpos,
                            4.1,
                            if rt.phase >= 1 { 12.5 } else { 10.0 },
                            1.40,
                            0.38,
                            if rt.phase >= 1 { 40 } else { 0 },
                        );
                    }
                }
                BossAction::TuskCharge => {
                    if rt.action_tick == 1 {
                        let _ = level.play_sound(
                            host,
                            "minecraft:entity.hoglin.angry",
                            bpos,
                            SoundSource::Hostile,
                            1.6,
                            0.58,
                        );
                    }
                    if (11..=21).contains(&rt.action_tick) {
                        let spd = if rt.phase >= 1 { 0.82 } else { 0.68 };
                        let _ = ent.set_velocity(
                            host,
                            [rt.charge_dir[0] * spd, 0.08, rt.charge_dir[2] * spd],
                        );
                        if rt.action_tick % 3 == 0 {
                            emit_ring_particles(host, level, pal, bpos, 1.8, rt.phase >= 1);
                            damage_players_in_radius(
                                host,
                                level,
                                ent,
                                bpos,
                                2.8,
                                if rt.phase >= 1 { 11.5 } else { 9.0 },
                                0.85,
                                0.72,
                                0,
                            );
                        }
                    }
                }
                BossAction::SeismicLeap => {
                    if rt.action_tick == 7 {
                        let _ = level.play_sound(
                            host,
                            "minecraft:entity.hoglin.angry",
                            bpos,
                            SoundSource::Hostile,
                            1.6,
                            0.70,
                        );
                        let _ = ent.set_velocity(
                            host,
                            [rt.charge_dir[0] * 1.15, 0.72, rt.charge_dir[2] * 1.15],
                        );
                    } else if rt.action_tick == 21 {
                        let _ = level.play_sound(
                            host,
                            "minecraft:item.mace.smash_ground_heavy",
                            bpos,
                            SoundSource::Hostile,
                            2.0,
                            0.80,
                        );
                        emit_ring_particles(host, level, pal, bpos, 3.0, true);
                        emit_ring_particles(host, level, pal, bpos, 5.5, true);
                        damage_players_in_radius(host, level, ent, bpos, 5.6, 16.5, 1.45, 0.70, 90);
                    }
                }
                BossAction::PhaseRoar | BossAction::Idle => {}
            }

            if rt.action_tick >= rt.action_max {
                rt.action = BossAction::Idle;
                rt.action_tick = 0;
                rt.action_max = 1;
            }
        } else if let Some((dist, tpos)) = nearest {
            let dx = tpos[0] - bpos[0];
            let dz = tpos[2] - bpos[2];
            let len = (dx * dx + dz * dz).sqrt().max(0.01);
            let dir = [dx / len, 0.0, dz / len];

            if rt.phase >= 1 && dist >= 6.0 && dist <= 22.0 && rt.leap_cooldown == 0 {
                rt.charge_dir = dir;
                rt.action = BossAction::SeismicLeap;
                rt.action_tick = 0;
                rt.action_max = 28;
                rt.leap_cooldown = 115;
                rt.skill_cooldown = 36;
            } else if dist <= 5.5 && rt.slam_cooldown == 0 {
                rt.action = BossAction::OverheadSlam;
                rt.action_tick = 0;
                rt.action_max = if rt.phase >= 1 { 20 } else { 22 };
                rt.slam_cooldown = if rt.phase >= 1 { 62 } else { 85 };
                rt.skill_cooldown = 30;
            } else if dist >= 6.5 && dist <= 20.0 && rt.skill_cooldown == 0 && rt.next_skill_idx % 2 == 0
            {
                rt.charge_dir = dir;
                rt.action = BossAction::TuskCharge;
                rt.action_tick = 0;
                rt.action_max = 25;
                rt.skill_cooldown = if rt.phase >= 1 { 65 } else { 95 };
                rt.next_skill_idx = rt.next_skill_idx.wrapping_add(1);
            } else if dist <= 4.4 && rt.skill_cooldown == 0 {
                rt.action = BossAction::SweepCleave;
                rt.action_tick = 0;
                rt.action_max = 14;
                rt.skill_cooldown = if rt.phase >= 1 { 42 } else { 62 };
                rt.next_skill_idx = rt.next_skill_idx.wrapping_add(1);
            }
        }

        // Queue animation packet to nearby players
        if anim_payload.is_some() && (rt.action != BossAction::Idle || state.tick % 4 == 0) {
            let pkt = BossAnimPacket {
                entity_id: bid as i32,
                phase: rt.phase,
                action: rt.action as u8,
                action_tick: rt.action_tick,
                action_max: rt.action_max,
            };
            for (player, _, ppos) in &ow_players {
                if (ppos[0] - bpos[0]).powi(2) + (ppos[2] - bpos[2]).powi(2) <= 72.0 * 72.0 {
                    payloads_to_send.push((*player, pkt));
                }
            }
        }

        state.active_boss_states.insert(bid, rt);
    }

    for (rift_id, sp, count) in spawn_requests {
        summon_phase2_reinforcements(host, state, rift_id, sp, count);
    }

    if let Some(sender) = anim_payload {
        for (player, pkt) in payloads_to_send {
            let _ = sender.send(host, player, &pkt);
        }
    }
}

pub fn drop_boss_trophy_loot(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [f64; 3],
) {
    let drops: [(&str, u32); 5] = [
        ("minecraft:heavy_core", 1),
        ("minecraft:netherite_scrap", 3),
        ("minecraft:netherite_upgrade_smithing_template", 1),
        ("minecraft:gold_block", 2),
        ("minecraft:enchanted_golden_apple", 1),
    ];
    for (idx, &(item_id, count)) in drops.iter().enumerate() {
        let Ok(ident) = Identifier::parse(item_id) else {
            continue;
        };
        let Some(key) = host.item_key(&ident) else {
            continue;
        };
        let Some(stack) = ItemStack::new(key, count) else {
            continue;
        };
        let ang = (idx as f64) * 1.25;
        let _ = level.spawn_item_with_motion(
            host,
            pos[0],
            pos[1] + 0.8,
            pos[2],
            stack,
            [ang.cos() * 0.14, 0.32, ang.sin() * 0.14],
            10,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase2_triggers_only_at_or_below_half_health() {
        let mut rt = BossRuntime::new(1, [0, 64, 0]);
        assert!(!rt.should_enter_phase2(200.0, 320.0));
        assert!(!rt.should_enter_phase2(160.1, 320.0));
        assert!(rt.should_enter_phase2(160.0, 320.0));
        assert!(rt.should_enter_phase2(45.0, 320.0));
        assert!(!rt.should_enter_phase2(0.0, 320.0));

        rt.phase = 1;
        assert!(!rt.should_enter_phase2(120.0, 320.0));
    }

    #[test]
    fn sovereign_detection_covers_hoglin_brute_boss_and_legacy_wither() {
        let tags = vec![
            "rift_bleed:sovereign".to_owned(),
            "rift_bleed:hoglin_sovereign".to_owned(),
            "rift_bleed:rift_3".to_owned(),
        ];
        assert!(is_sovereign_entity("minecraft:piglin_brute", &tags));
        assert!(!is_sovereign_entity("minecraft:piglin_brute", &["rift_bleed:citadel_guard".to_owned()]));
        assert!(is_sovereign_entity("minecraft:wither", &[]));
    }
}
