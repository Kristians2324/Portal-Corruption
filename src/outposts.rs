use crate::bastion::{all_players_far_from, is_fillable_terrain_void, overworld_player_positions};
use crate::corruption::{is_nether_terrain_block, is_water_like};
use crate::mobs::{is_piglin_or_hoglin, paint_biome_column};
use crate::state::{ConnectedWasteland, PendingOutpost, RiftState};
use crate::types::{
    NetherFlavor, OVERWORLD, OVERWORLD_MAX_Y, OVERWORLD_MIN_Y, OutpostKind, OutpostSite,
    RiftSource, horiz_dist_sq, spatial_hash, strip_ns,
};
use mod_api::{
    BlockEdit, BlockRun, BlockState, BlockUpdateFlags, Compound, EquipmentSlot, Heightmap,
    Identifier, ItemStack, LevelRef, ServerHost, SoundSource, Tag, Text,
};

const OUTPOST_CHECK_INTERVAL_TICKS: u64 = 120;
const OUTPOST_OFFSET_TICK: u64 = 60;
const MIN_OUTPOST_PORTAL_DIST: i64 = 120;
const MIN_OUTPOST_SPACING: i64 = 250;
const MIN_HIGH_VALUE_SPACING: i64 = 340;
const MIN_UNDERGROUND_SPACING: i64 = 210;
const MIN_SURFACE_UNDERGROUND_SPACING: i64 = 120;
const MIN_OUTPOST_BASTION_SPACING: i64 = 210;
const MIN_OUTPOST_CITADEL_SPACING: i64 = 210;
const MIN_PLAYER_DIST_FOR_OUTPOST: i64 = 120;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum OMat {
    Air = 0,
    Blackstone = 1,
    PolishedBricks = 2,
    CrackedBricks = 3,
    ChiseledBlackstone = 4,
    GildedBlackstone = 5,
    Obsidian = 6,
    CryingObsidian = 7,
    Basalt = 8,
    PolishedBasalt = 9,
    RedNetherBricks = 10,
    NetherBricks = 11,
    CrimsonStem = 12,
    StrippedCrimsonStem = 13,
    CrimsonPlanks = 14,
    CrimsonFence = 15,
    SoulSoil = 16,
    SoulSand = 17,
    Magma = 18,
    Shroomlight = 19,
    NetherWartBlock = 20,
    IronBars = 21,
    Chain = 22,
    Campfire = 23,
    SoulCampfire = 24,
    SoulFire = 25,
    GoldBlock = 26,
    IronBlock = 27,
    AncientDebris = 28,
    Lava = 29,
    SoulLantern = 30,
    HayBlock = 31,
    WarpedStem = 32,
    StrippedWarpedStem = 33,
    WarpedPlanks = 34,
    WarpedFence = 35,
    WarpedWartBlock = 36,
    BoneBlock = 37,
    DeepslateBricks = 38,
    PolishedDeepslate = 39,
    SmoothBasalt = 40,
    Glowstone = 41,
    Cobblestone = 42,
    MossyCobblestone = 43,
    StoneBricks = 44,
    CrackedStoneBricks = 45,
    MossyStoneBricks = 46,
    CobbledDeepslate = 47,
    OakLog = 48,
    StrippedOakLog = 49,
    OakPlanks = 50,
    OakFence = 51,
    DarkOakLog = 52,
    DarkOakPlanks = 53,
    DarkOakFence = 54,
    CoarseDirt = 55,
    Lantern = 56,
    RedWool = 57,
    BrownWool = 58,
    RedCarpet = 59,
    CopperBlock = 60,
    RawIronBlock = 61,
    RawGoldBlock = 62,
    CoalBlock = 63,
    BlastFurnace = 64,
    Smoker = 65,
    Composter = 66,
    Barrel = 67,
    Anvil = 68,
    SmithingTable = 69,
    Grindstone = 70,
    Rail = 71,
    NetherGoldOre = 72,
    DeepslateIronOre = 73,
    DeepslateGoldOre = 74,
    Tnt = 75,
    WhiteWool = 76,
    Torch = 77,
    SoulTorch = 78,
    CrimsonNylium = 79,
    Bricks = 80,
    CutCopper = 81,
    OxidizedCutCopper = 82,
    SpruceLog = 83,
    SprucePlanks = 84,
    SpruceFence = 85,
    PolishedBlackstone = 86,
    Terracotta = 87,
    MudBricks = 88,
}

/// Spawn weights strictly inverse to structure loot value (sum = 101 across all 12 archetypes):
/// common frontier structures appear regularly, industrial fortresses are uncommon, and the
/// Plundered War-Treasury is ~1% (very rare, yet possible in mature wastelands).
pub fn outpost_rarity_weight(kind: OutpostKind) -> u64 {
    match kind {
        OutpostKind::HoglinVillage => 20,
        OutpostKind::PlunderCaravan => 17,
        OutpostKind::HoglinMineshaft => 13,
        OutpostKind::SiegeWatchtower => 12,
        OutpostKind::SunkenBurrowVault => 10,
        OutpostKind::BoneCatacomb => 8,
        OutpostKind::TuskSiegeDam => 6,
        OutpostKind::SubterraneanMagmaCistern => 5,
        OutpostKind::InfernalFoundry => 4,
        OutpostKind::ArenaPit => 3,
        OutpostKind::SteppedNetherZiggurat => 2,
        OutpostKind::AlchemistSpire => 1,
    }
}

pub fn wasteland_eligible_for_outpost(
    rift: &RiftSource,
    wasteland: ConnectedWasteland,
) -> Option<OutpostKind> {
    if rift.contained || rift.pacified || rift.regressing {
        return None;
    }

    // Wide landmark pacing: structures stay spaced far across large corrupted territories
    // instead of crowding around portals or forming clusters.
    let (min_blocks, min_ring) = match wasteland.total_outposts_placed {
        0 => (165_000, 155),
        1 => (430_000, 210),
        2 => (800_000, 265),
        3 => (1_280_000, 320),
        n => {
            let extra = (n - 3) as u64;
            (
                1_280_000 + extra * 650_000,
                320 + ((extra as i32) * 52),
            )
        }
    };
    if wasteland.total_corrupted_blocks < min_blocks || wasteland.max_ring_radius < min_ring {
        return None;
    }

    let pool: &[OutpostKind] = if wasteland.total_corrupted_blocks >= 800_000
        && wasteland.total_outposts_placed >= 2
    {
        &OutpostKind::ALL
    } else if wasteland.total_corrupted_blocks >= 430_000 && wasteland.total_outposts_placed >= 1 {
        &[
            OutpostKind::HoglinVillage,
            OutpostKind::PlunderCaravan,
            OutpostKind::HoglinMineshaft,
            OutpostKind::SiegeWatchtower,
            OutpostKind::SunkenBurrowVault,
            OutpostKind::BoneCatacomb,
            OutpostKind::TuskSiegeDam,
            OutpostKind::SubterraneanMagmaCistern,
            OutpostKind::InfernalFoundry,
        ]
    } else {
        &[
            OutpostKind::HoglinVillage,
            OutpostKind::PlunderCaravan,
            OutpostKind::HoglinMineshaft,
            OutpostKind::SiegeWatchtower,
            OutpostKind::SunkenBurrowVault,
            OutpostKind::BoneCatacomb,
        ]
    };

    let total_weight: u64 = pool.iter().map(|&k| outpost_rarity_weight(k)).sum();
    let roll = spatial_hash(
        rift.center[0],
        rift.outposts_placed as i32,
        rift.center[2],
        rift.id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (wasteland.total_outposts_placed as u64).wrapping_mul(0x517C_C1B7_2722_0A95)
            ^ 0x0A10_57EED,
    );
    let mut ticket = roll % total_weight.max(1);
    for &kind in pool {
        let w = outpost_rarity_weight(kind);
        if ticket < w {
            return Some(kind);
        }
        ticket -= w;
    }
    pool.first().copied()
}

#[cfg(test)]
pub fn site_clear_for_outpost(state: &RiftState, cx: i32, cz: i32) -> bool {
    site_clear_for_outpost_kind(state, cx, cz, OutpostKind::HoglinVillage)
}

pub fn site_clear_for_outpost_kind(
    state: &RiftState,
    cx: i32,
    cz: i32,
    kind: OutpostKind,
) -> bool {
    let p_sq = MIN_OUTPOST_PORTAL_DIST * MIN_OUTPOST_PORTAL_DIST;
    let b_sq = MIN_OUTPOST_BASTION_SPACING * MIN_OUTPOST_BASTION_SPACING;
    let c_sq = MIN_OUTPOST_CITADEL_SPACING * MIN_OUTPOST_CITADEL_SPACING;
    let probe = [cx, 64, cz];
    let underground = kind.is_underground();

    if horiz_dist_sq(probe, [0, 64, 0]) < 80 * 80 {
        return false;
    }
    let clear_rifts = state
        .rifts
        .iter()
        .all(|r| horiz_dist_sq(r.center, probe) >= p_sq);
    let clear_citadels = state
        .citadels
        .iter()
        .all(|c| {
            let min_d = if underground { MIN_SURFACE_UNDERGROUND_SPACING } else { MIN_OUTPOST_CITADEL_SPACING };
            horiz_dist_sq(*c, probe) >= min_d * min_d
        });
    let _ = c_sq;
    let clear_outposts = state.outposts.iter().all(|o| {
        let min_d = if underground != o.kind.is_underground() {
            MIN_SURFACE_UNDERGROUND_SPACING
        } else if underground {
            MIN_UNDERGROUND_SPACING
        } else if kind.is_high_value() && o.kind.is_high_value() {
            MIN_HIGH_VALUE_SPACING
        } else {
            MIN_OUTPOST_SPACING
        };
        horiz_dist_sq(o.center, probe) >= min_d * min_d
    });
    let clear_bastions = state.bastions.iter().all(|b| {
        let min_d = if underground { MIN_SURFACE_UNDERGROUND_SPACING } else { MIN_OUTPOST_BASTION_SPACING };
        horiz_dist_sq(b.center, probe) >= min_d * min_d
    });
    let _ = b_sq;

    clear_rifts && clear_citadels && clear_outposts && clear_bastions
}

pub fn release_outpost_chunks(host: &mut dyn ServerHost, level: LevelRef, state: &mut RiftState) {
    if let Some(pending) = state.pending_outpost.take() {
        for c in pending.forced_chunks {
            if let Some(cref) = level.chunk_ref(host, c) {
                let _ = cref.set_forced(host, false);
            }
        }
    }
    for c in state.outpost_release_chunks.drain(..) {
        if let Some(cref) = level.chunk_ref(host, c) {
            let _ = cref.set_forced(host, false);
        }
    }
    state.outpost_release_ttl = 0;
}

pub fn tick_outposts(host: &mut dyn ServerHost, level: LevelRef, state: &mut RiftState) {
    if state.outpost_release_ttl > 0 {
        state.outpost_release_ttl -= 1;
        if state.outpost_release_ttl == 0 {
            for c in state.outpost_release_chunks.drain(..) {
                if let Some(cref) = level.chunk_ref(host, c) {
                    let _ = cref.set_forced(host, false);
                }
            }
        }
    }

    if state.pending_outpost.is_some() {
        process_pending_outpost(host, level, state);
        return;
    }

    if state.paused || state.tick % OUTPOST_CHECK_INTERVAL_TICKS != OUTPOST_OFFSET_TICK {
        return;
    }
    if state.rifts.is_empty() {
        return;
    }

    let player_positions = overworld_player_positions(host);
    let len = state.rifts.len();
    let start = ((state.tick / OUTPOST_CHECK_INTERVAL_TICKS) as usize) % len;

    for off in 0..len {
        let idx = (start + off) % len;
        let wasteland = state.connected_wasteland_for(idx);
        let rift = &state.rifts[idx];
        let Some(kind) = wasteland_eligible_for_outpost(rift, wasteland) else {
            continue;
        };

        let half = outpost_half_extent(kind);
        let radius = ((rift.max_radius_sq.max(wasteland.total_area_radius_sq) as f64).sqrt() as i32)
            .max(rift.ring_radius);
        let inner = (MIN_OUTPOST_PORTAL_DIST as i32) + 4;
        let outer = (radius - (half / 2 + 2)).max(inner + 4);
        if radius < inner + 4 {
            continue;
        }

        let mut picked: Option<([i32; 3], u64)> = None;
        for attempt in 0..48u64 {
            let h = spatial_hash(
                rift.center[0],
                rift.outposts_placed as i32,
                rift.center[2],
                state.seed ^ state.tick ^ attempt.wrapping_mul(0x517C_C1B7_2722_0A95),
            );
            let angle = ((h & 0xFFFF) as f64 / 65535.0) * std::f64::consts::TAU;
            let span = (outer - inner + 1).max(1) as u64;
            let dist = inner + (((h >> 16) % span) as i32);
            let cx = rift.center[0] + (angle.cos() * f64::from(dist)).round() as i32;
            let cz = rift.center[2] + (angle.sin() * f64::from(dist)).round() as i32;

            if !site_clear_for_outpost_kind(state, cx, cz, kind) {
                continue;
            }
            if !all_players_far_from(&player_positions, [cx, 64, cz], MIN_PLAYER_DIST_FOR_OUTPOST) {
                continue;
            }
            if !state.is_quart_corrupted([cx, rift.center[1], cz]) {
                continue;
            }
            let corners_loaded = [(-half, -half), (-half, half), (half, -half), (half, half), (0, 0)]
                .into_iter()
                .all(|(dx, dz)| level.is_loaded(host, [cx + dx, 64, cz + dz]));
            if corners_loaded {
                let dummy = PendingOutpost {
                    rift_id: rift.id,
                    center: [cx, rift.center[1], cz],
                    kind,
                    flavor: rift.flavor,
                    roll: h,
                    forced_chunks: Vec::new(),
                    queued_tick: state.tick,
                };
                if validate_and_resolve_outpost_floor(host, level, state, &dummy).is_none() {
                    continue;
                }
            }
            picked = Some(([cx, rift.center[1], cz], h));
            break;
        }

        if let Some((center, roll)) = picked {
            stage_pending_outpost(host, level, state, rift.id, center, kind, rift.flavor, roll);
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stage_pending_outpost(
    host: &mut dyn ServerHost,
    level: LevelRef,
    state: &mut RiftState,
    rift_id: u64,
    center: [i32; 3],
    kind: OutpostKind,
    flavor: NetherFlavor,
    roll: u64,
) {
    let half = outpost_half_extent(kind) + 6;
    let min_cx = (center[0] - half) >> 4;
    let max_cx = (center[0] + half) >> 4;
    let min_cz = (center[2] - half) >> 4;
    let max_cz = (center[2] + half) >> 4;

    let mut forced_chunks = Vec::new();
    for ccx in min_cx..=max_cx {
        for ccz in min_cz..=max_cz {
            let chunk = [ccx, ccz];
            if let Some(cref) = level.chunk_ref(host, chunk)
                && cref.set_forced(host, true)
            {
                forced_chunks.push(chunk);
            }
        }
    }

    state.pending_outpost = Some(PendingOutpost {
        rift_id,
        center,
        kind,
        flavor,
        roll,
        forced_chunks,
        queued_tick: state.tick,
    });
}

fn process_pending_outpost(host: &mut dyn ServerHost, level: LevelRef, state: &mut RiftState) {
    let Some(pending) = state.pending_outpost.clone() else {
        return;
    };

    let Some(rift_idx) = state.rifts.iter().position(|r| r.id == pending.rift_id) else {
        release_outpost_chunks(host, level, state);
        return;
    };
    if state.rifts[rift_idx].contained
        || state.rifts[rift_idx].pacified
        || !site_clear_for_outpost_kind(state, pending.center[0], pending.center[2], pending.kind)
    {
        release_outpost_chunks(host, level, state);
        return;
    }

    let players = overworld_player_positions(host);
    if !all_players_far_from(&players, pending.center, MIN_PLAYER_DIST_FOR_OUTPOST) {
        release_outpost_chunks(host, level, state);
        return;
    }

    if state.tick.saturating_sub(pending.queued_tick) > 240 {
        release_outpost_chunks(host, level, state);
        return;
    }

    let all_loaded = !pending.forced_chunks.is_empty()
        && pending
            .forced_chunks
            .iter()
            .all(|[cx, cz]| level.is_loaded(host, [cx << 4, 64, cz << 4]));
    if !all_loaded {
        return;
    }

    state.pending_outpost = None;

    let Some(floor_y) = validate_and_resolve_outpost_floor(host, level, state, &pending) else {
        state.outpost_release_chunks = pending.forced_chunks;
        state.outpost_release_ttl = 6;
        return;
    };

    build_outpost_structure(
        host,
        level,
        state,
        pending.center[0],
        floor_y,
        pending.center[2],
        pending.kind,
        pending.flavor,
        pending.roll,
    );

    if let Some(rift) = state.rifts.iter_mut().find(|r| r.id == pending.rift_id) {
        rift.outposts_placed += 1;
    }
    state.outposts.push(OutpostSite {
        center: [pending.center[0], floor_y, pending.center[2]],
        kind: pending.kind,
        flavor: pending.flavor,
    });
    state.outpost_release_chunks = pending.forced_chunks;
    state.outpost_release_ttl = 6;
    state.dirty = true;

    // Quiet chat by default: only rare, high-value structures broadcast across chat!
    if pending.kind.is_high_value() {
        let msg = format!(
            "[Rift Bleed] A colossal {} has risen from the blight near ({}, {}, {})!",
            pending.kind.display_name(),
            pending.center[0],
            floor_y,
            pending.center[2]
        );
        for player in host.players().server_players() {
            if player
                .dimension(host)
                .is_some_and(|d| d.to_string() == OVERWORLD)
            {
                let _ = player.tell(host, Text::literal(msg.clone()));
                if let Some(ppos) = player.entity().position(host)
                    && horiz_dist_sq([ppos[0] as i32, 64, ppos[2] as i32], pending.center) <= 320 * 320
                {
                    let _ = level.play_sound(
                        host,
                        "minecraft:block.anvil.place",
                        ppos,
                        SoundSource::Hostile,
                        0.5,
                        0.6,
                    );
                }
            }
        }
    }
}

pub fn outpost_half_extent(kind: OutpostKind) -> i32 {
    match kind {
        OutpostKind::HoglinVillage => 27,
        OutpostKind::InfernalFoundry => 28,
        OutpostKind::SiegeWatchtower => 28,
        OutpostKind::BoneCatacomb => 25,
        OutpostKind::ArenaPit => 28,
        OutpostKind::AlchemistSpire => 28,
        OutpostKind::HoglinMineshaft => 25,
        OutpostKind::SunkenBurrowVault => 24,
        OutpostKind::SubterraneanMagmaCistern => 25,
        OutpostKind::PlunderCaravan => 27,
        OutpostKind::SteppedNetherZiggurat => 26,
        OutpostKind::TuskSiegeDam => 27,
    }
}

fn validate_and_resolve_outpost_floor(
    host: &dyn ServerHost,
    ow: LevelRef,
    state: &RiftState,
    pending: &PendingOutpost,
) -> Option<i32> {
    let half = outpost_half_extent(pending.kind);
    let step = (half / 2).max(6);
    let mut probe_cols = Vec::with_capacity(9);
    for dx in [-step, 0, step] {
        for dz in [-step, 0, step] {
            probe_cols.push((pending.center[0] + dx, pending.center[2] + dz));
        }
    }

    let hs: Vec<i32> = host
        .surface_heights(OVERWORLD, &probe_cols, Heightmap::MotionBlockingNoLeaves)
        .ok()?
        .into_iter()
        .flatten()
        .collect();
    if hs.len() < probe_cols.len() {
        return None;
    }

    let min_h = *hs.iter().min()?;
    let max_h = *hs.iter().max()?;

    let mut corrupted_hits = 0usize;
    let mut water_hits = 0usize;
    let mut lava_hits = 0usize;
    for (idx, (px, pz)) in probe_cols.iter().enumerate() {
        let p = [*px, hs[idx] - 1, *pz];
        if state.is_quart_corrupted(p) {
            corrupted_hits += 1;
        }
        if let Some(key) = ow.block(host, p) {
            let name = key.id(host);
            let s = strip_ns(&name);
            if is_water_like(&name) {
                water_hits += 1;
            } else if matches!(s, "lava" | "flowing_lava") {
                lava_hits += 1;
            } else if is_nether_terrain_block(&name)
                || matches!(
                    s,
                    "obsidian" | "basalt" | "blackstone" | "magma_block" | "polished_basalt"
                )
            {
                corrupted_hits += 1;
            }
        }
        if let Some(top) = ow.block(host, [*px, hs[idx], *pz])
            && is_water_like(&top.id(host))
        {
            water_hits += 1;
        }
    }

    if pending.kind.is_underground() {
        if min_h < 44 || water_hits > 4 || corrupted_hits < 2 {
            return None;
        }
        let jitter = ((pending.roll >> 8) % 11) as i32 - 5;
        let max_safe = (min_h - 26).max(OVERWORLD_MIN_Y + 14);
        let target_y = match pending.kind {
            OutpostKind::SubterraneanMagmaCistern => (min_h - 54 + jitter).min(-10),
            OutpostKind::HoglinMineshaft => min_h - 38 + jitter,
            _ => min_h - 28 + jitter,
        };
        return Some(target_y.clamp(OVERWORLD_MIN_Y + 14, max_safe));
    }

    if max_h - min_h > 26 || min_h < 42 || max_h > 190 {
        return None;
    }

    if water_hits > 1 || lava_hits > 3 || corrupted_hits < 5 {
        return None;
    }

    let mut sorted = hs;
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2] - 1;
    Some(median.clamp(OVERWORLD_MIN_Y + 8, OVERWORLD_MAX_Y - 36))
}

#[inline]
fn push_range(u: &mut Vec<(i32, OMat)>, y0: i32, y1: i32, mat: OMat) {
    for dy in y0..=y1 {
        u.push((dy, mat));
    }
}

#[inline]
fn push_brazier_top(u: &mut Vec<(i32, OMat)>, top_solid_y: i32, base: OMat, flame: OMat) {
    u.push((top_solid_y, base));
    u.push((top_solid_y + 1, flame));
}

#[inline]
fn push_hanging_chandelier(u: &mut Vec<(i32, OMat)>, ceiling_y: i32, chain_blocks: i32) {
    for off in 1..=chain_blocks {
        u.push((ceiling_y - off, OMat::Chain));
    }
    u.push((ceiling_y - chain_blocks - 1, OMat::Shroomlight));
}

/// Pure column geometry blueprint shared across all twelve surface & underground invasion archetypes.
fn plan_outpost_column(
    kind: OutpostKind,
    dx: i32,
    dz: i32,
    roll: u64,
) -> (OMat, Vec<(i32, OMat)>) {
    match kind {
        OutpostKind::HoglinVillage => plan_hoglin_village_col(dx, dz, roll),
        OutpostKind::InfernalFoundry => plan_infernal_foundry_col(dx, dz, roll),
        OutpostKind::SiegeWatchtower => plan_siege_watchtower_col(dx, dz, roll),
        OutpostKind::BoneCatacomb => plan_bone_catacomb_col(dx, dz, roll),
        OutpostKind::ArenaPit => plan_arena_pit_col(dx, dz, roll),
        OutpostKind::AlchemistSpire => plan_alchemist_spire_col(dx, dz, roll),
        OutpostKind::HoglinMineshaft => plan_hoglin_mineshaft_col(dx, dz, roll),
        OutpostKind::SunkenBurrowVault => plan_sunken_burrow_vault_col(dx, dz, roll),
        OutpostKind::SubterraneanMagmaCistern => plan_subterranean_magma_cistern_col(dx, dz, roll),
        OutpostKind::PlunderCaravan => plan_plunder_caravan_col(dx, dz, roll),
        OutpostKind::SteppedNetherZiggurat => plan_stepped_nether_ziggurat_col(dx, dz, roll),
        OutpostKind::TuskSiegeDam => plan_tusk_siege_dam_col(dx, dz, roll),
    }
}

#[inline]
fn bastion_core_mix(dx: i32, dy: i32, dz: i32, roll: u64) -> OMat {
    // Heavy vanilla Bastion masonry clumsily patched with scavenged Overworld stone & brick courses.
    let band = spatial_hash(dx >> 1, dy, dz >> 1, roll ^ 0xBA57_1001) % 10;
    let fine = spatial_hash(dx, dy, dz, roll ^ 0xBA57_1002) % 12;
    if band == 0 && fine < 4 {
        return OMat::GildedBlackstone;
    }
    match (dy % 5, fine) {
        (0, 0..=5) => OMat::PolishedBricks,
        (0, _) => OMat::CobbledDeepslate,
        (_, 0..=3) => OMat::Blackstone,
        (_, 4..=5) => OMat::CrackedBricks,
        (_, 6..=7) => OMat::Cobblestone,
        (_, 8..=9) => OMat::CrackedStoneBricks,
        (3, _) => OMat::DeepslateBricks,
        _ => OMat::StoneBricks,
    }
}

#[inline]
fn overworld_patch_mix(dx: i32, dy: i32, dz: i32, roll: u64) -> OMat {
    // Richer Overworld stone, mossy rock, and red clay bricks hastily mortared onto Bastion bases.
    let patch = spatial_hash(dx >> 1, dy >> 1, dz >> 1, roll ^ 0x07E2_1001) % 10;
    let fine = spatial_hash(dx, dy, dz, roll ^ 0x07E2_1002) % 10;
    match (patch, fine) {
        (0..=2, _) => OMat::Cobblestone,
        (3, 0..=5) => OMat::MossyCobblestone,
        (3, _) => OMat::MossyStoneBricks,
        (4..=5, 0..=4) => OMat::StoneBricks,
        (4..=5, _) => OMat::CrackedStoneBricks,
        (6, _) => OMat::Bricks,
        (7, 0..=5) => OMat::Blackstone,
        (7, _) => OMat::CrackedBricks,
        (8, _) => OMat::CobbledDeepslate,
        _ => OMat::PolishedBlackstone,
    }
}

#[inline]
fn industrial_smelt_mix(dx: i32, dy: i32, dz: i32, roll: u64) -> OMat {
    let fine = spatial_hash(dx, dy, dz, roll ^ 0x5317_2002) % 12;
    match (dy % 4, fine) {
        (_, 0..=2) => OMat::CobbledDeepslate,
        (_, 3..=4) => OMat::Blackstone,
        (0, 5..=8) => OMat::PolishedBasalt,
        (_, 5..=6) => OMat::Bricks,
        (_, 7..=8) => OMat::Cobblestone,
        (2, 9) => OMat::CutCopper,
        (_, 10) => OMat::CrackedBricks,
        _ => OMat::DeepslateBricks,
    }
}

#[inline]
fn brute_timber_mix(dx: i32, dy: i32, dz: i32, roll: u64) -> OMat {
    let beam = (dy % 4 == 0) && ((dx + dz).abs() % 2 == 0);
    if beam {
        return if (dx ^ dz) & 1 == 0 {
            OMat::OakLog
        } else {
            OMat::DarkOakLog
        };
    }
    match spatial_hash(dx, dy, dz, roll ^ 0x713B_3003) % 7 {
        0 | 1 => OMat::OakPlanks,
        2 | 3 => OMat::DarkOakPlanks,
        4 => OMat::SprucePlanks,
        5 => OMat::CrimsonPlanks,
        _ => OMat::Cobblestone,
    }
}

#[inline]
fn crude_roof_cap(dx: i32, dz: i32, roll: u64) -> OMat {
    let h = spatial_hash(dx >> 1, 7, dz >> 1, roll ^ 0xB00F_4004) % 9;
    match h {
        0 | 1 => OMat::DarkOakPlanks,
        2 | 3 => OMat::Bricks,
        4 => OMat::SprucePlanks,
        5 => OMat::CutCopper,
        6 => OMat::Cobblestone,
        7 => OMat::Obsidian,
        _ => OMat::CrackedBricks,
    }
}

#[inline]
fn parapet_tooth(dx: i32, dz: i32, roll: u64) -> i32 {
    let h = spatial_hash(dx, 99, dz, roll ^ 0x7007_5005) % 8;
    match h {
        0 | 1 => 2,
        2..=4 => 1,
        _ => 0,
    }
}

fn push_boar_gate_arch(u: &mut Vec<(i32, OMat)>, lateral: i32, arch_bot: i32, arch_top: i32, tusk_z_face: bool) {
    // Signature chunky Piglin Bastion Boar-Snout archway (brutishly crowned with Overworld oak & gold teeth).
    let al = lateral.abs();
    if al >= 4 {
        return;
    }
    let clear_h = if al <= 1 {
        arch_bot
    } else if al == 2 {
        arch_bot - 1
    } else {
        arch_bot - 2
    };
    for dy in clear_h.max(4)..=arch_top {
        let m = if dy == clear_h && al <= 1 && tusk_z_face {
            OMat::GoldBlock
        } else if dy == arch_top && al == 3 {
            OMat::GildedBlackstone
        } else if dy == clear_h + 1 && al == 0 {
            OMat::Shroomlight
        } else if dy % 2 == 0 {
            OMat::Obsidian
        } else {
            OMat::PolishedBricks
        };
        u.push((dy, m));
    }
    if al == 3 {
        u.push((arch_top + 1, OMat::BoneBlock));
        u.push((arch_top + 2, OMat::BoneBlock));
    }
}

fn push_crooked_copper_chimney(
    u: &mut Vec<(i32, OMat)>,
    dx_off: i32,
    dz_off: i32,
    base_y: i32,
    rim_h: i32,
    use_copper_cap: bool,
    open_south: bool,
    roll: u64,
) {
    let adx = dx_off.abs();
    let adz = dz_off.abs();
    if adx > 2 || adz > 2 {
        return;
    }
    let rim_h = rim_h + if adx == 2 && adz == 2 { -1 } else { 0 };
    if adx == 2 || adz == 2 {
        for dy in base_y..=rim_h {
            if open_south && dz_off == 2 && adx == 0 && dy <= 3 {
                continue;
            }
            let m = if use_copper_cap && dy >= rim_h - 3 {
                if dy % 2 == 0 {
                    OMat::CutCopper
                } else {
                    OMat::OxidizedCutCopper
                }
            } else if dy == 5 || dy == 11 || dy == 17 {
                OMat::DarkOakLog
            } else {
                industrial_smelt_mix(dx_off, dy, dz_off, roll)
            };
            u.push((dy, m));
        }
    } else if adx == 1 || adz == 1 {
        for dy in base_y..=(rim_h - 1) {
            if open_south && dz_off == 1 && dx_off == 0 && dy == 2 {
                u.push((dy, OMat::IronBars));
                continue;
            }
            let m = if dy <= 4 || dy >= rim_h - 3 {
                OMat::Obsidian
            } else {
                OMat::Bricks
            };
            u.push((dy, m));
        }
    } else {
        u.push((1, OMat::Lava));
        push_range(u, 4, rim_h - 4, OMat::Blackstone);
        u.push((rim_h - 3, OMat::Magma));
        u.push((rim_h - 2, OMat::Campfire));
    }
}

fn push_timber_prop_strut(u: &mut Vec<(i32, OMat)>, top_y: i32, step_out: i32) {
    // Clumsy brute diagonal oak log brace supporting overhanging Bastion upper floors.
    let start_y = (top_y - 3 + step_out).clamp(1, top_y);
    push_range(u, start_y, top_y, OMat::DarkOakLog);
}

fn plan_hoglin_village_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Bastion Hoglin Kraals & Great Timber Stables (half = 27, height up to dy = 22):
    // Vanilla `bastion/hoglin_stable` skeleton scaled up & upgraded clumsily with rich Overworld
    // mossy cobble, oak/spruce lofts, red brick smokehouse & overflowing muddy boar kraals.
    let ax = dx.abs();
    let mut u = Vec::new();

    let in_west_keep = (-23..=6).contains(&dx) && (-24..=-1).contains(&dz);
    let in_east_loft = (9..=24).contains(&dx) && (-19..=6).contains(&dz);
    let in_bridge = (6..=10).contains(&dx) && (-13..=-8).contains(&dz);
    let in_sw_kraal = (-23..=4).contains(&dx) && (1..=23).contains(&dz);
    let in_se_kraal = (7..=24).contains(&dx) && (7..=22).contains(&dz);
    let in_gate_court = (-5..=7).contains(&dx) && (17..=25).contains(&dz);

    if !(in_west_keep || in_east_loft || in_bridge || in_sw_kraal || in_se_kraal || in_gate_court) {
        return (OMat::Air, u);
    }

    let floor = if in_west_keep || in_east_loft {
        if (dx + dz).abs() % 4 == 0 {
            OMat::Cobblestone
        } else if dz < -16 {
            OMat::StoneBricks
        } else {
            OMat::Blackstone
        }
    } else if in_sw_kraal && (-20..=2).contains(&dx) && (4..=19).contains(&dz) {
        if roll % 3 == 0 {
            OMat::SoulSoil
        } else {
            OMat::CoarseDirt
        }
    } else if in_se_kraal && (10..=21).contains(&dx) && (10..=19).contains(&dz) {
        if roll % 2 == 0 {
            OMat::CoarseDirt
        } else {
            OMat::MudBricks
        }
    } else {
        overworld_patch_mix(dx, 0, dz, roll)
    };

    // 1. Thick Chunky Smokehouse Chimney Bulging on Far-West Wall (-23..=-19, -15..=-11).
    if (-23..=-19).contains(&dx) && (-15..=-11).contains(&dz) {
        let wall = dx == -23 || dx == -19 || dz == -15 || dz == -11;
        if wall {
            for dy in 1..=21 {
                u.push((
                    dy,
                    if dy >= 15 {
                        OMat::Bricks
                    } else if dy == 10 {
                        OMat::OakLog
                    } else {
                        bastion_core_mix(dx, dy, dz, roll)
                    },
                ));
            }
        } else if dx == -21 && dz == -13 {
            u.push((1, OMat::Smoker));
            push_range(&mut u, 3, 19, OMat::Cobblestone);
            u.push((20, OMat::Campfire));
        } else {
            push_range(&mut u, 1, 20, OMat::Bricks);
        }
        return (floor, u);
    }

    // 2. NW Two-Tiered Cantilevered Bastion Hoglin Barn-Keep (-23..=6, -24..=-1).
    if in_west_keep {
        // Ground footprint stops at dz = -3; Upper tier cantilevers clumsily outward to dz = -1!
        let in_lower = dz <= -3;
        let in_upper_overhang = dz >= -2;

        if in_upper_overhang {
            if dz == -2 && (dx % 4 == 0) {
                push_range(&mut u, 1, 7, OMat::DarkOakLog);
            }
            let overhang_wall = dx == -23 || dx == 6 || dz == -1;
            let gable_h = 15 + ((dx + 9).abs() <= 7) as i32 * 2 + ((dx + 9).abs() <= 3) as i32 * 2;
            u.push((8, OMat::SprucePlanks));
            if overhang_wall {
                let top = gable_h + parapet_tooth(dx, dz, roll);
                for dy in 9..=top {
                    u.push((
                        dy,
                        if dy <= 11 {
                            brute_timber_mix(dx, dy, dz, roll)
                        } else if dy == 13 && (dx + dz).abs() % 3 == 0 {
                            OMat::IronBars
                        } else {
                            overworld_patch_mix(dx, dy, dz, roll)
                        },
                    ));
                }
            } else {
                u.push((gable_h, crude_roof_cap(dx, dz, roll)));
                u.push((gable_h + 1, OMat::DarkOakPlanks));
            }
            return (floor, u);
        }

        let lower_wall = dx == -23 || dx == 6 || dz == -24 || dz == -3;
        let main_south_gate = dz == -3 && (-12..=-5).contains(&dx);
        let east_loft_door = dx == 6 && (-13..=-8).contains(&dz);
        let roof_h = 16 + ((dx + 9).abs() <= 8) as i32 * 2 + ((dx + 9).abs() <= 4) as i32 * 2;

        if lower_wall {
            if main_south_gate {
                push_boar_gate_arch(&mut u, dx + 8, 6, 9, true);
                for dy in 10..=roof_h {
                    u.push((dy, brute_timber_mix(dx, dy, dz, roll)));
                }
            } else {
                let top = roof_h + parapet_tooth(dx, dz, roll);
                for dy in 1..=top {
                    if east_loft_door && ((1..=4).contains(&dy) || (9..=12).contains(&dy)) {
                        continue;
                    }
                    let m = if dy <= 7 {
                        bastion_core_mix(dx, dy, dz, roll)
                    } else if dy == 8 {
                        OMat::OakLog
                    } else if (dy == 11 || dy == 12) && (dx + dz).abs() % 5 == 0 {
                        OMat::IronBars
                    } else {
                        brute_timber_mix(dx, dy, dz, roll)
                    };
                    u.push((dy, m));
                }
            }
            return (floor, u);
        }

        // Chunky thick Bastion-and-Oak interior pillars + Ground->Loft Stairs (dx in 3..=4, dz in -11..=-5).
        let stair_col = (3..=4).contains(&dx) && (-11..=-5).contains(&dz);
        if stair_col {
            let h = 1 + (dz + 11); // -11->1 .. -5->7
            push_range(&mut u, 1, h, OMat::OakPlanks);
        } else if (dx == -15 || dx == -4) && (dz == -18 || dz == -9) {
            push_range(&mut u, 1, 8, OMat::OakLog);
        }
        // Upper floor deck dy = 8 across NW barn (cut cleanly for stairwell!).
        if !((3..=4).contains(&dx) && (-10..=-5).contains(&dz)) {
            u.push((8, OMat::OakPlanks));
        }

        // Pitched Bastion-Timber Barn Roof + Interior Hay Piles & Hoist Chandeliers.
        u.push((roof_h, OMat::DarkOakPlanks));
        u.push((roof_h + 1, crude_roof_cap(dx, dz, roll)));
        if (dx == -21 || dx == -20) && (-21..=-18).contains(&dz) {
            push_range(&mut u, 1, 2, OMat::HayBlock);
        } else if (-17..=-14).contains(&dx) && dz == -22 {
            push_range(&mut u, 9, 10, OMat::HayBlock);
        } else if dx == -9 && dz == -14 {
            push_hanging_chandelier(&mut u, roof_h, 2);
        }
        let _ = in_lower;
        return (floor, u);
    }

    // 3. Elevated Crooked Timber-and-Stone Bridge Connecting West Stable -> East Loft (dy = 8).
    if in_bridge {
        if (dx == 6 || dx == 10) && (dz == -13 || dz == -8) {
            push_range(&mut u, 1, 7, OMat::DarkOakLog);
        }
        u.push((8, OMat::PolishedBlackstone));
        if dz == -13 || dz == -8 {
            push_range(&mut u, 9, 10, OMat::Cobblestone);
            u.push((11, OMat::DarkOakFence));
            if dx == 8 {
                u.push((12, OMat::Lantern));
            }
        }
        return (floor, u);
    }

    // 4. East Offset Sow-Gallery & Butcher Bastion (9..=24, -19..=6).
    if in_east_loft {
        let wall = dx == 9 || dx == 24 || dz == -19 || dz == 6;
        let west_door = dx == 9 && (-12..=-9).contains(&dz);
        let south_door = dz == 6 && (14..=17).contains(&dx);
        let top_h = 15 + parapet_tooth(dx, dz, roll);
        if wall {
            for dy in 1..=top_h {
                if (west_door && ((1..=4).contains(&dy) || (9..=12).contains(&dy)))
                    || (south_door && dy <= 4)
                {
                    continue;
                }
                let m = if dy <= 6 {
                    overworld_patch_mix(dx, dy, dz, roll)
                } else if dy == 8 {
                    OMat::DarkOakLog
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }

        // Internal Staircase along dx in 21..=22, dz in -4..=3 rising North -> dy = 8.
        if (21..=22).contains(&dx) && (-4..=3).contains(&dz) {
            push_range(&mut u, 1, 4 - dz, OMat::OakPlanks); // 3->1 .. -4->8
        } else {
            u.push((8, OMat::SprucePlanks));
        }
        u.push((14, OMat::DarkOakPlanks));
        u.push((15, crude_roof_cap(dx, dz, roll)));
        if dx == 12 && dz == -17 {
            u.push((1, OMat::HayBlock));
            u.push((9, OMat::HayBlock));
        } else if dx == 16 && dz == -6 {
            push_hanging_chandelier(&mut u, 14, 1);
        }
        return (floor, u);
    }

    // 5. South Giant Boar-Snout Timber Gate (dx in -5..=7, dz in 17..=25) & Terraced Muddy Kraals!
    if in_gate_court && dz >= 21 {
        let side_pylon = dx <= -3 || dx >= 5;
        if side_pylon {
            for dy in 1..=(11 + parapet_tooth(dx, dz, roll)) {
                u.push((dy, bastion_core_mix(dx, dy, dz, roll)));
            }
        } else {
            push_boar_gate_arch(&mut u, dx - 1, 6, 10, dz == 25);
        }
        return (floor, u);
    }

    // Thick Rugged Kraal Retaining Walls & Elevated Feeding Walkways (`dy = 6`).
    let on_kraal_wall = (in_sw_kraal && (dx == -23 || dx == 4 || dz == 1 || dz == 23))
        || (in_se_kraal && (dx == 7 || dx == 24 || dz == 7 || dz == 22));
    let pen_gate = (dz == 1 && (-6..=-2).contains(&dx))
        || (dx == 4 && (11..=14).contains(&dz))
        || (dx == 7 && (11..=14).contains(&dz));
    if on_kraal_wall && !pen_gate {
        let top = 3 + ((dx + dz).abs() % 3 == 0) as i32 * 2;
        for dy in 1..=top {
            u.push((
                dy,
                if dy == top && dy >= 4 {
                    OMat::OakFence
                } else if dy == 1 {
                    overworld_patch_mix(dx, dy, dz, roll)
                } else {
                    OMat::DarkOakLog
                },
            ));
        }
    } else if in_sw_kraal && (dx <= -19 && (5..=21).contains(&dz)) {
        // Cantilevered wooden feeder shed along the far West kraal rim!
        if dx == -20 && (dz == 5 || dz == 13 || dz == 21) {
            push_range(&mut u, 1, 5, OMat::OakLog);
        }
        u.push((6, OMat::OakPlanks));
        if dx == -22 && dz % 3 == 0 {
            u.push((1, OMat::HayBlock));
        }
    } else if in_se_kraal && dx == 19 && (13..=17).contains(&dz) {
        u.push((1, OMat::HayBlock));
        if dz == 15 {
            u.push((2, OMat::Lantern));
        }
    }

    let _ = ax;
    (floor, u)
}

fn plan_infernal_foundry_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Bastion Slag-Forge & Copper Smeltery (half = 28, towering up to dy = 32):
    // Hulking asymmetric Bastion blast fortress flanking a sunken molten slag canyon, joined
    // by a high `bastion/bridge`-style ingot span, brick/copper smeltery domes & log gantry scaffolds!
    let ax = dx.abs();
    let mut u = Vec::new();

    let in_west_bastion = (-26..=-7).contains(&dx) && (-24..=11).contains(&dz);
    let in_sw_vault = (-24..=-8).contains(&dx) && (12..=25).contains(&dz);
    let in_east_smelter = (8..=26).contains(&dx) && (-20..=21).contains(&dz);
    let in_chasm = (-6..=7).contains(&dx) && (-18..=19).contains(&dz);

    if !(in_west_bastion || in_sw_vault || in_east_smelter || in_chasm) {
        return (OMat::Air, u);
    }

    let in_lava_north = (-4..=5).contains(&dx) && (-16..=-6).contains(&dz);
    let in_lava_south = (-4..=5).contains(&dx) && (4..=14).contains(&dz);
    let is_lower_catwalk = (in_chasm && !in_lava_north && !in_lava_south) || (ax <= 1 && in_chasm);

    let floor = if in_lava_north || in_lava_south {
        if is_lower_catwalk {
            OMat::Obsidian
        } else {
            OMat::Lava
        }
    } else if in_sw_vault {
        OMat::Obsidian
    } else if (dx + dz).abs() % 5 == 0 {
        OMat::CobbledDeepslate
    } else {
        bastion_core_mix(dx, 0, dz, roll)
    };

    // 1. Massive Asymmetric Brick-and-Obsidian West Blast Stack (-17, -14, height = 32)
    //    & Bright Copper-Clad East Smelter Dome (18, -6, height = 25).
    if (-19..=-15).contains(&dx) && (-16..=-12).contains(&dz) {
        push_crooked_copper_chimney(&mut u, dx + 17, dz + 14, 1, 32, false, true, roll);
        return (floor, u);
    }
    if (16..=20).contains(&dx) && (-8..=-4).contains(&dz) {
        push_crooked_copper_chimney(&mut u, dx - 18, dz + 6, 1, 25, true, true, roll);
        return (floor, u);
    }

    // 2. Central Molten Chasm + High Span Bastion Ingot Bridge (dy = 10) + Timber Hoist Crane!
    if in_chasm {
        // Low slag rim along chasm edge keeps lava strictly sunk & off walkways.
        if (dx == -6 || dx == 7) && (in_lava_north || in_lava_south) {
            u.push((1, OMat::CobbledDeepslate));
        }
        // Central bridge pier rising solidly at dx in -1..=1, dz in -5..=3 and high span at dy = 10.
        let on_high_bridge = (-5..=3).contains(&dz);
        if (dx == -6 || dx == 7 || (ax <= 1 && (-5..=-4).contains(&dz))) && on_high_bridge {
            push_range(&mut u, 1, 9, bastion_core_mix(dx, 4, dz, roll));
        }
        if on_high_bridge {
            u.push((10, OMat::PolishedBlackstone));
            if dz == -5 || dz == 3 {
                u.push((11, OMat::CobbledDeepslate));
                u.push((12, if ax % 3 == 0 { OMat::OakLog } else { OMat::IronBars }));
            }
            // High Overhead Oak Timber Crane Spanning Over the Bridge (dy = 17)!
            if (-3..=1).contains(&dz) && dx == 0 {
                push_range(&mut u, 11, 16, OMat::DarkOakLog);
            }
            if (-2..=0).contains(&dz) {
                u.push((17, OMat::OakPlanks));
                if dz == -1 && (dx == -3 || dx == 4) {
                    u.push((16, OMat::Chain));
                    u.push((15, OMat::Chain));
                    u.push((14, OMat::RawGoldBlock));
                }
            }
        }
        return (floor, u);
    }

    // 3. West 2-Story Towering Bastion Blast Hall (-26..=-7, -24..=11).
    if in_west_bastion {
        let on_wall = dx == -26 || dx == -7 || dz == -24 || dz == 11;
        let east_bridge_arch = dx == -7 && (-4..=2).contains(&dz);
        let south_arch = dz == 11 && (-18..=-12).contains(&dx);
        let top_h = 20 + parapet_tooth(dx, dz, roll);

        if on_wall {
            if east_bridge_arch {
                push_range(&mut u, 1, 4, OMat::Obsidian);
                push_boar_gate_arch(&mut u, dz + 1, 14, 17, false);
            } else {
                for dy in 1..=top_h {
                    if south_arch && dy <= 5 {
                        continue;
                    }
                    let m = if dy == 10 || dy == 18 {
                        OMat::DarkOakLog
                    } else if (dy == 5 || dy == 6 || dy == 13 || dy == 14) && (dx + dz).abs() % 4 == 0 {
                        OMat::IronBars
                    } else {
                        bastion_core_mix(dx, dy, dz, roll)
                    };
                    u.push((dy, m));
                }
            }
            return (floor, u);
        }

        // Stairs dx in -10..=-9, dz in 1..=9 climbing cleanly from dy = 1 -> dy = 10!
        if (-10..=-9).contains(&dx) && (1..=9).contains(&dz) {
            push_range(&mut u, 1, dz, OMat::Cobblestone);
        } else if !((-10..=-9).contains(&dx) && (2..=9).contains(&dz)) {
            u.push((10, OMat::PolishedDeepslate));
        }

        // Heavy Cantilevered Timber Hoarding Overhang along East rim + Roof Vault Beams.
        if dx == -8 && dz.abs() <= 16 {
            u.push((18, OMat::OakLog));
        }
        u.push((18, OMat::Obsidian));
        u.push((19, crude_roof_cap(dx, dz, roll)));
        if dx == -23 && dz == 6 {
            u.push((1, OMat::CoalBlock));
            u.push((2, OMat::CoalBlock));
        } else if dx == -22 && dz == -5 {
            u.push((1, OMat::RawIronBlock));
            u.push((11, OMat::CopperBlock));
        } else if (dx == -13 && dz == -19) || (dx == -16 && dz == 4) {
            push_hanging_chandelier(&mut u, 18, 2);
        }
        return (floor, u);
    }

    // 4. South-West Bastion Overseer Treasury Vault (-24..=-8, 12..=25).
    if in_sw_vault {
        let on_wall = dx == -24 || dx == -8 || dz == 12 || dz == 25;
        let north_door = dz == 12 && (-17..=-14).contains(&dx);
        let top_h = 11 + parapet_tooth(dx, dz, roll);
        if on_wall {
            for dy in 1..=top_h {
                if north_door && dy <= 4 {
                    continue;
                }
                let m = if dy == 9 {
                    OMat::GildedBlackstone
                } else if dy == 5 && (dx == -12 || dz == 18) {
                    OMat::IronBars
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }
        u.push((9, OMat::Obsidian));
        u.push((10, OMat::CutCopper));
        if (-21..=-20).contains(&dx) && (21..=22).contains(&dz) {
            u.push((1, OMat::GoldBlock));
            if dx == -21 && dz == 21 {
                u.push((2, OMat::IronBlock));
            }
        }
        return (floor, u);
    }

    // 5. East Offset Copper-Clad Quench Hall & Scaffolding Loft (8..=26, -20..=21).
    if in_east_smelter {
        let wall = dx == 8 || dx == 26 || dz == -20 || dz == 21;
        let bridge_open = dx == 8 && (-4..=2).contains(&dz);
        let south_gate = dz == 21 && (14..=19).contains(&dx);
        let top_h = 16 + parapet_tooth(dx, dz, roll);
        if wall {
            if bridge_open {
                push_range(&mut u, 1, 5, OMat::CobbledDeepslate);
                push_boar_gate_arch(&mut u, dz + 1, 14, 17, false);
            } else {
                for dy in 1..=top_h {
                    if south_gate && dy <= 5 {
                        continue;
                    }
                    let m = if dy >= 13 {
                        OMat::CutCopper
                    } else if dy == 8 {
                        OMat::OakLog
                    } else {
                        overworld_patch_mix(dx, dy, dz, roll)
                    };
                    u.push((dy, m));
                }
            }
            return (floor, u);
        }

        // Stairs dx in 10..=11, dz in 6..=14 climbing North to dy = 10.
        if (10..=11).contains(&dx) && (6..=14).contains(&dz) {
            push_range(&mut u, 1, 15 - dz, OMat::StoneBricks);
        } else if !((10..=11).contains(&dx) && (6..=13).contains(&dz)) {
            u.push((10, OMat::OakPlanks));
        }
        u.push((15, OMat::PolishedBasalt));
        u.push((16, if dx % 3 == 0 { OMat::CutCopper } else { OMat::Bricks }));
        if dx == 23 && (-17..=-15).contains(&dz) {
            u.push((1, OMat::CopperBlock));
            u.push((2, OMat::RawGoldBlock));
        } else if dx == 19 && dz == 6 {
            push_hanging_chandelier(&mut u, 15, 2);
        }
    }

    (floor, u)
}

fn plan_siege_watchtower_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Warband Bastion Barracks & Crooked Hold (half = 28, height up to dy = 30):
    // Vanilla `bastion/housing_units` meets rough Overworld fortifications:
    // Multi-tiered cantilevered bunk-cells bolted on oak struts around a central timber court,
    // adjoining an offset 3-story Bastion War-Keep with boar-gate & ragged barricade breastworks!
    let ax = dx.abs();
    let mut u = Vec::new();

    let in_housing_west = (-25..=4).contains(&dx) && (-24..=2).contains(&dz);
    let in_east_keep = (8..=25).contains(&dx) && (-23..=6).contains(&dz);
    let in_skybridge = (-12..=9).contains(&dx) && (1..=6).contains(&dz);
    let in_se_smithy = (10..=23).contains(&dx) && (9..=21).contains(&dz);
    let in_south_yard = (-20..=21).contains(&dx) && (3..=24).contains(&dz);

    if !(in_housing_west || in_east_keep || in_skybridge || in_se_smithy || in_south_yard) {
        return (OMat::Air, u);
    }

    let floor = if in_housing_west || in_east_keep {
        if (dx + dz).abs() % 5 == 0 {
            OMat::StoneBricks
        } else if dx > 8 {
            bastion_core_mix(dx, 0, dz, roll)
        } else {
            OMat::OakPlanks
        }
    } else if in_se_smithy {
        OMat::Cobblestone
    } else {
        overworld_patch_mix(dx, 0, dz, roll)
    };

    // 1. NW Cantilevered 3-Tier Bastion Housing Stack (-25..=4, -24..=2).
    if in_housing_west {
        // Tier 1 covers -25..=4, -24..=-2; Tier 2 overhangs South to dz=2; Tier 3 rises on -25..=-8!
        let in_overhang_balcony = dz >= -1;
        if in_overhang_balcony {
            if dz == 0 && dx % 5 == 0 {
                push_timber_prop_strut(&mut u, 7, 1);
            }
            let b_wall = dx == -25 || dx == 4 || dz == 2;
            u.push((8, OMat::OakPlanks));
            if b_wall {
                let b_door = dz == 2 && (-10..=-7).contains(&dx);
                let top = 14 + parapet_tooth(dx, dz, roll);
                for dy in 9..=top {
                    if b_door && dy <= 12 {
                        continue;
                    }
                    u.push((dy, brute_timber_mix(dx, dy, dz, roll)));
                }
            } else {
                u.push((14, OMat::DarkOakPlanks));
                u.push((15, crude_roof_cap(dx, dz, roll)));
            }
            return (floor, u);
        }

        let in_tier3_west = dx <= -8 && dz <= -6;
        let base_roof = if in_tier3_west { 21 } else { 15 };
        let top_h = base_roof + parapet_tooth(dx, dz, roll);
        let on_wall = dx == -25 || dx == 4 || dz == -24 || dz == -2;
        let south_gate = dz == -2 && (-4..=1).contains(&dx);
        let bridge_door = dx == 4 && (-2..=1).contains(&dz);
        let step_wall_mid = dx == -8 && dz <= -6;
        let step_wall_south = dz == -6 && (-25..=-8).contains(&dx);
        let step_door_south = step_wall_south && (-17..=-14).contains(&dx);

        if on_wall || step_wall_mid || step_wall_south {
            for dy in 1..=top_h {
                if on_wall && ((south_gate && dy <= 5) || (bridge_door && (9..=12).contains(&dy))) {
                    continue;
                }
                if !on_wall
                    && (step_wall_mid || step_wall_south)
                    && (dy <= 14 || (step_door_south && dy <= 19))
                {
                    continue;
                }
                let m = if dy <= 7 {
                    bastion_core_mix(dx, dy, dz, roll)
                } else if dy == 8 || dy == 15 {
                    OMat::OakLog
                } else if (dy == 11 || dy == 18) && (dx + dz).abs() % 4 == 0 {
                    OMat::IronBars
                } else {
                    brute_timber_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }

        // West Chimney + Bunks + Floor-Linking Stairs!
        if (-23..=-21).contains(&dx) && (-21..=-19).contains(&dz) {
            push_range(&mut u, 1, base_roof + 2, OMat::Bricks);
            if dx == -22 && dz == -20 {
                u.push((base_roof + 3, OMat::Campfire));
            }
            return (floor, u);
        }

        // Stairs 1->8 along dx in -22..=-21, dz in -10..=-4.
        let on_stair_1 = (-22..=-21).contains(&dx) && (-10..=-4).contains(&dz);
        // Stairs 8->15 along dx in -11..=-10, dz in -21..=-15.
        let on_stair_2 = (-11..=-10).contains(&dx) && (-21..=-15).contains(&dz);
        if on_stair_1 {
            push_range(&mut u, 1, dz + 11, OMat::OakPlanks); // -10->1 .. -4->7
        }
        if !((-22..=-21).contains(&dx) && (-9..=-4).contains(&dz)) {
            u.push((8, OMat::SprucePlanks));
        }
        if on_stair_2 {
            push_range(&mut u, 8, dz + 29, OMat::OakPlanks); // -21->8 .. -15->14
        }
        if in_tier3_west && !((-11..=-10).contains(&dx) && (-20..=-15).contains(&dz)) {
            u.push((15, OMat::DarkOakPlanks));
        }

        u.push((base_roof - 1, OMat::DarkOakPlanks));
        u.push((base_roof, crude_roof_cap(dx, dz, roll)));

        // Wool Sleeping Bunk Cubbies on Tiers 1 & 2!
        let bunk_z = (-17..=-15).contains(&dz) || (-12..=-10).contains(&dz) || (-6..=-4).contains(&dz);
        if bunk_z && (-18..=-14).contains(&dx) {
            let post = (dx == -18 || dx == -14) && matches!(dz, -17 | -15 | -12 | -10 | -6 | -4);
            if post {
                push_range(&mut u, 1, 12, OMat::DarkOakLog);
            } else {
                let w = if (dx + dz) % 2 == 0 { OMat::RedWool } else { OMat::BrownWool };
                u.push((1, w));
                u.push((9, w));
            }
        }
        if (dx == -4 && dz == -16) || (dx == -14 && dz == -12) {
            push_hanging_chandelier(&mut u, if dx == -14 { 15 } else { 15 }, 1);
        }
        return (floor, u);
    }

    // 2. Crooked Timber-Clamped Skybridge Linking Bunk Tier 2 -> Keep Tier 2 (dy = 8).
    if in_skybridge {
        if (dx == -8 || dx == 7) && (dz == 2 || dz == 5) {
            push_range(&mut u, 1, 7, OMat::DarkOakLog);
        }
        u.push((8, OMat::OakPlanks));
        if dz == 2 || dz == 5 {
            u.push((9, OMat::OakFence));
            if dx % 5 == 0 {
                u.push((10, OMat::Lantern));
            }
        }
        return (floor, u);
    }

    // 3. East Asymmetric 3-Story Crooked Bastion Keep (8..=25, -23..=6, Corner Turret up to dy=30).
    if in_east_keep {
        let wall = dx == 8 || dx == 25 || dz == -23 || dz == 6;
        let corner_turret = dx >= 17 && dz <= -14;
        let west_door = dx == 8 && (-13..=-10).contains(&dz);
        let bridge_door = dx == 8 && (2..=5).contains(&dz);
        let south_door = dz == 6 && (14..=18).contains(&dx);

        if wall {
            let max_h = if corner_turret { 29 } else { 22 } + parapet_tooth(dx, dz, roll);
            for dy in 1..=max_h {
                if (west_door && dy <= 4)
                    || (bridge_door && (9..=12).contains(&dy))
                    || (south_door && dy <= 4)
                {
                    continue;
                }
                let m = if dy == 8 || dy == 15 || dy == 22 {
                    OMat::DarkOakLog
                } else if (dy == 11 || dy == 18) && (dx == 17 || dz == -8) {
                    OMat::IronBars
                } else if dy >= 24 && (dx == 20 || dz == -18) {
                    OMat::RedWool
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            if corner_turret && dx == 21 && dz == -19 {
                push_brazier_top(&mut u, 30, OMat::Obsidian, OMat::SoulCampfire);
            }
            return (floor, u);
        }

        // Stairs 1->8 (dx=22, dz in -5..=1), 8->15 (dx=10, dz in -5..=1), 15->22 (dx=22, dz in -13..=-7).
        if dx == 22 && (-5..=1).contains(&dz) {
            push_range(&mut u, 1, dz + 6, OMat::StoneBricks);
        }
        if !(dx == 22 && (-5..=0).contains(&dz)) {
            u.push((8, OMat::PolishedBricks));
        }
        if dx == 10 && (-5..=1).contains(&dz) {
            push_range(&mut u, 8, 15 - (dz + 1), OMat::StoneBricks);
        }
        if !(dx == 10 && (-4..=1).contains(&dz)) {
            u.push((15, OMat::PolishedBricks));
        }
        if dx == 22 && (-13..=-7).contains(&dz) {
            push_range(&mut u, 15, dz + 29, OMat::OakPlanks);
        }
        if !(dx == 22 && (-13..=-8).contains(&dz)) {
            u.push((22, OMat::Obsidian));
        }
        if corner_turret {
            u.push((27, OMat::DarkOakPlanks));
            u.push((28, crude_roof_cap(dx, dz, roll)));
        }
        if dx == 15 && dz == -9 {
            push_hanging_chandelier(&mut u, 8, 1);
            push_hanging_chandelier(&mut u, 15, 1);
        }
        return (floor, u);
    }

    // 4. SE Covered Bastion Drill Forge Shed (10..=23, 9..=21).
    if in_se_smithy {
        let post = (dx == 10 || dx == 23) && (dz == 9 || dz == 21);
        if post {
            push_range(&mut u, 1, 5, OMat::DarkOakLog);
        } else if (dx == 23 || dz == 21) && (dx + dz).abs() % 2 == 0 {
            push_range(&mut u, 1, 3, overworld_patch_mix(dx, 2, dz, roll));
        }
        u.push((5, OMat::OakPlanks));
        if (11..=22).contains(&dx) && (10..=20).contains(&dz) {
            u.push((6, crude_roof_cap(dx, dz, roll)));
        }
        return (floor, u);
    }

    // 5. Jagged Broken Outer Palisades & Boar Gatehead along South Yard (dz in 22..=24).
    if dz >= 22 {
        if (-5..=2).contains(&dx) {
            push_boar_gate_arch(&mut u, dx + 1, 6, 9, dz == 24);
        } else {
            let h = 4 + parapet_tooth(dx, dz, roll) + if ax % 5 == 0 { 2 } else { 0 };
            for dy in 1..=h {
                u.push((
                    dy,
                    if dy <= 2 {
                        overworld_patch_mix(dx, dy, dz, roll)
                    } else {
                        OMat::DarkOakLog
                    },
                ));
            }
            if dx % 7 == 0 {
                u.push((h + 1, OMat::Lantern));
            }
        }
    } else if ax <= 1 && dz == 14 {
        if dx == 0 {
            u.push((1, OMat::Cobblestone));
            u.push((2, OMat::Campfire));
        } else {
            u.push((1, OMat::DarkOakLog));
        }
    }

    (floor, u)
}

fn plan_bone_catacomb_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Ossuary Bastion Cairns & Leaning Rib-Shrine (half = 25, height up to dy = 24):
    // Asymmetric Soul-Valley Bastion Necropolis with off-center NW bone-and-mossy-cobble crypt tower,
    // giant leaning fossil ribs, and Overworld-patched temple steps over soul-fire pits.
    let ax = dx.abs();
    let az = dz.abs();
    let cheb = ax.max(az);
    let r_sq = dx * dx + dz * dz;
    let in_nw_bastion = (-23..=-10).contains(&dx) && (-23..=-10).contains(&dz);
    let mut u = Vec::new();

    if r_sq > 576 && !in_nw_bastion {
        return (OMat::Air, u);
    }

    let on_avenue = ax <= 2 || az <= 2;
    let floor = if on_avenue || cheb <= 11 || in_nw_bastion {
        if roll % 4 == 0 {
            OMat::MossyStoneBricks
        } else {
            OMat::CobbledDeepslate
        }
    } else if roll % 3 == 0 {
        OMat::SoulSand
    } else {
        OMat::SoulSoil
    };

    // 1. Offset NW Mossy-Cobble & Bone Bastion Reliquary Keep (-23..=-10, -23..=-10, height 23).
    if in_nw_bastion {
        let wall = dx == -23 || dx == -10 || dz == -23 || dz == -10;
        let east_door = dx == -10 && (-17..=-14).contains(&dz);
        let south_door = dz == -10 && (-17..=-14).contains(&dx);
        let top_h = 22 + parapet_tooth(dx, dz, roll);
        if wall {
            for dy in 1..=top_h {
                if (east_door || south_door) && dy <= 4 {
                    continue;
                }
                let m = if dy % 4 == 0 {
                    OMat::BoneBlock
                } else if dy <= 8 {
                    overworld_patch_mix(dx, dy, dz, roll)
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }
        if dx == -12 && (-21..=-15).contains(&dz) {
            push_range(&mut u, 1, dz + 22, OMat::MossyStoneBricks);
        }
        if !(dx == -12 && (-21..=-16).contains(&dz)) {
            u.push((8, OMat::DeepslateBricks));
        }
        u.push((16, OMat::OakPlanks));
        u.push((17, OMat::Obsidian));
        if dx == -16 && dz == -16 {
            push_brazier_top(&mut u, 18, OMat::SoulSoil, OMat::SoulCampfire);
        }
        return (floor, u);
    }

    // 2. Jagged Outer Cairn Rampart Arc & Leaning Fossil Ribs (r_sq in 441..=576).
    if r_sq >= 441 {
        if !(ax <= 2 || az <= 2) {
            let h = 4 + parapet_tooth(dx, dz, roll) + if (dx * 2 + dz).rem_euclid(7) == 0 { 3 } else { 0 };
            for dy in 1..=h {
                u.push((
                    dy,
                    if dy >= 5 {
                        OMat::BoneBlock
                    } else {
                        overworld_patch_mix(dx, dy, dz, roll)
                    },
                ));
            }
            if h >= 7 && (ax + az) % 2 == 0 {
                u.push((h + 1, OMat::SoulLantern));
            }
        }
        return (floor, u);
    }

    // 3. Asymmetric Giant Leaning Rib-Arches Over Main Approaches.
    if ((dx == 17 || dx == -16) && az <= 4) || (dz == 17 && ax <= 4) {
        if ax == 4 || az == 4 {
            push_range(&mut u, 1, 10, OMat::BoneBlock);
        } else if !(ax == 0 || az == 0) {
            push_range(&mut u, 8, 11, OMat::BoneBlock);
        }
        return (floor, u);
    }

    // 4. Stepped Mossy Overworld-Stone Temple Ziggurat & Gilded Sanctum Vault.
    if (12..=14).contains(&cheb) {
        if ax <= 2 || az <= 2 {
            push_range(&mut u, 5, 6, OMat::DeepslateBricks);
        } else {
            let step_h = 15 - cheb;
            push_range(&mut u, 1, step_h, OMat::MossyStoneBricks);
            if (ax == az) && cheb == 13 {
                u.push((step_h + 1, OMat::SoulLantern));
            }
        }
        return (floor, u);
    }

    if cheb <= 11 {
        if (ax == 4 || ax == 10) && (az == 4 || az == 10) {
            push_range(&mut u, 1, 4, OMat::BoneBlock);
        }
        u.push((5, OMat::DeepslateBricks));

        if ax >= 10 && az >= 10 {
            push_range(&mut u, 6, 11, OMat::BoneBlock);
            u.push((12, OMat::Obsidian));
            u.push((13, OMat::SoulLantern));
            return (floor, u);
        }

        if ax <= 1 && (6..=9).contains(&dz) {
            push_range(&mut u, 6, 15 - dz, OMat::BoneBlock);
            return (floor, u);
        }

        if cheb <= 5 {
            if cheb == 5 {
                let col_or_wall = ax >= 4 || az >= 4 || (ax % 2 == 1 && az % 2 == 1);
                let upper_door = (ax <= 1 && az == 5) || (az <= 1 && ax == 5);
                for dy in 6..=13 {
                    if upper_door && dy <= 9 {
                        continue;
                    }
                    if col_or_wall || dy >= 12 {
                        u.push((dy, if dy == 9 || dy == 13 { OMat::DarkOakLog } else { OMat::BoneBlock }));
                    }
                }
            }
            if cheb <= 4 {
                push_range(&mut u, 6, 9, bastion_core_mix(dx, 7, dz, roll));
                if dx == 0 && dz == 0 {
                    u.push((10, OMat::CryingObsidian));
                    u.push((11, OMat::Shroomlight));
                    push_brazier_top(&mut u, 12, OMat::SoulSoil, OMat::SoulFire);
                }
            }
            let crown_top = if cheb <= 1 { 23 } else { 19 - cheb };
            push_range(&mut u, 13, crown_top, OMat::Obsidian);
            if dx == 0 && dz == 0 {
                push_brazier_top(&mut u, 23, OMat::SoulSoil, OMat::SoulFire);
            }
        }
    }

    (floor, u)
}

fn plan_arena_pit_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Tusk-Colosseum Bastion Pit (half = 28, jagged asymmetric stands up to dy = 26):
    // Crude brutalist Bastion amphitheater patched heavily with mossy cobble, oak plank stands,
    // overhanging Warlord Bastion box, corner horn pylons & iron beast gates!
    let ax = dx.abs();
    let az = dz.abs();
    // Skewed elliptical outer perimeter + East Beast Pen spur!
    let r_ell = dx * dx + (dz * dz * 115) / 100;
    let in_east_pen = (22..=27).contains(&dx) && az <= 5;
    let in_south_approach = (21..=28).contains(&dz) && ax <= 3;
    let mut u = Vec::new();

    if r_ell > 729 && !in_east_pen && !in_south_approach {
        return (OMat::Air, u);
    }

    let in_hazard_ring = (72..=90).contains(&r_ell) && ax > 4 && az > 4;
    let in_south_bunker = ax <= 4 && (16..=22).contains(&dz);
    let floor = if in_hazard_ring || in_south_bunker {
        OMat::Obsidian
    } else if ax <= 2 || az <= 2 {
        OMat::StoneBricks
    } else if r_ell < 196 {
        if roll % 3 == 0 { OMat::CoarseDirt } else { overworld_patch_mix(dx, 0, dz, roll) }
    } else {
        bastion_core_mix(dx, 0, dz, roll)
    };

    let in_cardinal_tunnel = (ax <= 2 && dz < 16) || az <= 2;

    if in_east_pen {
        let wall = dx == 27 || az == 5;
        if wall {
            push_range(&mut u, 1, 7, bastion_core_mix(dx, 4, dz, roll));
        }
        u.push((7, OMat::DarkOakLog));
        u.push((8, crude_roof_cap(dx, dz, roll)));
        return (floor, u);
    }

    if r_ell >= 576 {
        if in_cardinal_tunnel || in_south_approach {
            push_range(&mut u, 6, 16, bastion_core_mix(dx, 8, dz, roll));
            u.push((17, OMat::OakLog));
        } else {
            let pylon = ((dx + 19).abs() <= 2 && (dz + 16).abs() <= 2)
                || ((dx - 18).abs() <= 2 && (dz - 17).abs() <= 2)
                || ((dx + 17).abs() <= 2 && (dz - 18).abs() <= 2);
            let wall_top = if pylon { 24 } else { 16 + parapet_tooth(dx, dz, roll) };
            for dy in 1..=wall_top {
                let win = !pylon && ((5..=7).contains(&dy) || (11..=13).contains(&dy)) && (dx + dz).abs() % 3 != 0;
                let banner = (ax == 4 || az == 4) && (9..=13).contains(&dy);
                let m = if banner {
                    OMat::RedWool
                } else if win {
                    OMat::IronBars
                } else if dy == 4 || dy == 10 || dy == 15 {
                    OMat::DarkOakLog
                } else if dy >= 17 {
                    OMat::Obsidian
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            if (dx == -19 && dz == -16) || (dx == 18 && dz == 17) || (dx == -17 && dz == 18) {
                push_brazier_top(&mut u, 25, OMat::Magma, OMat::SoulCampfire);
            }
        }
        return (floor, u);
    }

    if in_south_bunker {
        let on_wall = ax == 4 || dz == 16 || dz == 22;
        let side_door = ax == 4 && (18..=20).contains(&dz);
        if on_wall && !side_door {
            push_range(&mut u, 1, 5, OMat::Obsidian);
        }
        u.push((6, OMat::StoneBricks));
        u.push((7, crude_roof_cap(dx, dz, roll)));
        return (floor, u);
    }

    // North Overhanging Warlord Bastion Throne Gallery (-7..=8, -25..=-14).
    if (-7..=8).contains(&dx) && (-25..=-14).contains(&dz) {
        push_range(&mut u, 1, 9, bastion_core_mix(dx, 5, dz, roll));
        let post = (dx == -7 || dx == 8) && (dz == -25 || dz == -14);
        let throne = dx == 0 && dz == -19;
        if post {
            push_range(&mut u, 10, 15, OMat::DarkOakLog);
        } else if throne {
            u.push((10, OMat::GoldBlock));
            u.push((11, OMat::GildedBlackstone));
        }
        u.push((15, OMat::RedWool));
        u.push((16, OMat::GildedBlackstone));
        return (floor, u);
    }
    if dx == -8 && (-22..=-13).contains(&dz) {
        push_range(&mut u, 1, -dz - 12, OMat::OakPlanks); // climbs seamlessly to dy = 10!
        return (floor, u);
    }

    if r_ell >= 196 {
        let in_beast_bay = (15..=21).contains(&ax) && az <= 5;
        if in_cardinal_tunnel || in_beast_bay {
            push_range(&mut u, 5, 9, OMat::OakPlanks);
            if in_beast_bay && ax == 15 && az > 2 {
                push_range(&mut u, 1, 4, OMat::IronBars);
            }
        } else {
            let r = (r_ell as f64).sqrt().floor() as i32;
            let tier_h = (r - 13).clamp(1, 10);
            for dy in 1..=tier_h {
                u.push((
                    dy,
                    if dy == tier_h && r % 2 == 0 {
                        OMat::SprucePlanks
                    } else {
                        overworld_patch_mix(dx, dy, dz, roll)
                    },
                ));
            }
            if r == 20 && (ax + az) % 7 == 0 {
                u.push((tier_h + 1, OMat::Lantern));
            }
        }
        return (floor, u);
    }

    if in_hazard_ring {
        if r_ell <= 80 && (dx + dz).abs() % 2 == 0 {
            u.push((1, OMat::Lava));
        } else {
            u.push((1, OMat::Magma));
        }
    } else if r_ell <= 9 {
        u.push((1, OMat::Obsidian));
        if r_ell <= 4 {
            u.push((2, OMat::GildedBlackstone));
        }
        if dx == 0 && dz == 0 {
            u.push((3, OMat::AncientDebris));
            u.push((4, OMat::SoulCampfire));
        }
    }

    (floor, u)
}

fn plan_alchemist_spire_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Plundered Grand Bastion Vault (High-Value Treasury, half = 28, height up to dy = 33):
    // Vanilla `bastion/treasure` rebuilt massive & richly Overworld-upgraded:
    // Four wildly asymmetric Corner Bastions + open interior Lava-Gold Chasm + high Vault Skybridges +
    // giant Central Boar-Crowned 3-Story Hoard Citadel!
    let ax = dx.abs();
    let az = dz.abs();
    let cheb = ax.max(az);
    let mut u = Vec::new();

    if ax + az > 49 {
        // Chamfered ragged outer Bastion silhouette instead of a flat 57x57 box!
        return (OMat::Air, u);
    }

    let in_nw_tower = (-25..=-13).contains(&dx) && (-25..=-13).contains(&dz);
    let in_ne_warehouse = (12..=25).contains(&dx) && (-25..=-12).contains(&dz);
    let in_se_crane = (13..=25).contains(&dx) && (13..=25).contains(&dz);
    let in_sw_redoubt = (-25..=-13).contains(&dx) && (13..=25).contains(&dz);
    let in_center_keep = (-10..=10).contains(&dx) && (-10..=10).contains(&dz);
    let in_se_skybridge = (10..=14).contains(&dx) && (10..=14).contains(&dz);
    let in_moat = (11..=14).contains(&cheb) && ax > 3 && az > 3 && !in_se_skybridge;

    let floor = if in_moat {
        OMat::Obsidian
    } else if ax <= 2 || az <= 2 || in_center_keep {
        if (dx + dz).abs() % 6 == 0 { OMat::GildedBlackstone } else { OMat::PolishedBlackstone }
    } else if in_ne_warehouse {
        OMat::OakPlanks
    } else {
        bastion_core_mix(dx, 0, dz, roll)
    };

    // 1. Irregular Jagged Outer Ramparts (cheb in 24..=27) & South Boar-Snout Treasury Gate!
    if cheb >= 24 && !(in_nw_tower || in_ne_warehouse || in_se_crane || in_sw_redoubt) {
        let south_gate = dz >= 24 && ax <= 4;
        if south_gate {
            push_boar_gate_arch(&mut u, dx, 6, 11, dz == 27);
            if dz == 25 {
                push_range(&mut u, 12, 14, OMat::OakLog);
            }
        } else {
            let wall_h = 11 + parapet_tooth(dx, dz, roll) + if ax <= 5 || az <= 5 { 2 } else { 0 };
            for dy in 1..=wall_h {
                let m = if dy == 6 || dy == 11 {
                    OMat::GildedBlackstone
                } else if dy == 9 && (dx + dz).abs() % 3 == 0 {
                    OMat::IronBars
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            if cheb == 26 && (ax + az) % 6 == 0 {
                u.push((wall_h + 1, OMat::SoulLantern));
            }
        }
        return (floor, u);
    }

    // 2. NW Towering Gilded & Copper Vault Bastion (-25..=-13, -25..=-13, height = 26).
    if in_nw_tower {
        let wall = dx == -25 || dx == -13 || dz == -25 || dz == -13;
        let door = (dx == -13 || dz == -13) && (-18..=-15).contains(&dx.max(dz));
        let top_h = 25 + parapet_tooth(dx, dz, roll);
        if wall {
            for dy in 1..=top_h {
                if door && dy <= 4 {
                    continue;
                }
                let m = if dy >= 19 {
                    if dy % 2 == 0 { OMat::CutCopper } else { OMat::GildedBlackstone }
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }
        u.push((9, OMat::Obsidian));
        u.push((17, OMat::DarkOakPlanks));
        u.push((22, OMat::CutCopper));
        if dx == -22 && dz == -22 {
            u.push((1, OMat::GoldBlock));
            u.push((2, OMat::RawGoldBlock));
        }
        return (floor, u);
    }

    // 3. NE Asymmetric Two-Story Overworld Plunder Barn-Warehouse (12..=25, -25..=-12, height = 16).
    if in_ne_warehouse {
        let wall = dx == 12 || dx == 25 || dz == -25 || dz == -12;
        let door = (dx == 12 && (-19..=-16).contains(&dz)) || (dz == -12 && (16..=19).contains(&dx));
        let roof = 14 + (3 - ((dx - 18).abs() / 2)).max(0);
        if wall {
            for dy in 1..=roof {
                if door && dy <= 4 {
                    continue;
                }
                let m = if dy <= 5 {
                    overworld_patch_mix(dx, dy, dz, roll)
                } else if dy == 6 {
                    OMat::OakLog
                } else {
                    brute_timber_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
            return (floor, u);
        }
        u.push((7, OMat::OakPlanks));
        u.push((roof, crude_roof_cap(dx, dz, roll)));
        if dx == 22 && dz == -22 {
            u.push((1, OMat::HayBlock));
            u.push((2, OMat::Barrel));
        } else if dx == 15 && dz == -22 {
            u.push((1, OMat::CopperBlock));
            u.push((2, OMat::IronBlock));
        }
        return (floor, u);
    }

    // 4. SE Hoist Crane Bastion (13..=25, 13..=25) & High Skybridge (10..=14, 10..=14) at dy = 10!
    if in_se_skybridge {
        if (dx == 11 && dz == 11) || (dx == 13 && dz == 13) {
            push_range(&mut u, 1, 9, OMat::DarkOakLog);
        }
        u.push((10, OMat::PolishedBlackstone));
        if (dx - dz).abs() >= 2 {
            u.push((11, OMat::OakFence));
        }
        return (floor, u);
    }
    if in_se_crane {
        let wall = dx == 13 || dx == 25 || dz == 13 || dz == 25;
        let bridge_door = dx == 13 && (13..=16).contains(&dz);
        let door = dz == 13 && (16..=19).contains(&dx);
        if wall {
            let h = 15 + parapet_tooth(dx, dz, roll);
            for dy in 1..=h {
                if (door && dy <= 4) || (bridge_door && (11..=14).contains(&dy)) {
                    continue;
                }
                u.push((dy, bastion_core_mix(dx, dy, dz, roll)));
            }
            return (floor, u);
        }
        u.push((10, OMat::DarkOakPlanks));
        if dx == 22 && dz == 22 {
            push_range(&mut u, 1, 18, OMat::OakLog);
        } else if (dx == 22 && (17..=21).contains(&dz)) || ((16..=21).contains(&dx) && dz == 17) {
            u.push((18, OMat::DarkOakLog));
            if dx == 16 {
                u.push((17, OMat::Chain));
                u.push((16, OMat::Chain));
                u.push((15, OMat::GoldBlock));
            }
        }
        return (floor, u);
    }

    // 5. SW Crumbling Bastion Plugged Clumsily With Timber Hoarding (-25..=-13, 13..=25).
    if in_sw_redoubt {
        let wall = dx == -25 || dx == -13 || dz == 13 || dz == 25;
        let door = (dx == -13 && (17..=20).contains(&dz)) || (dz == 13 && (-20..=-17).contains(&dx));
        if wall {
            let h = 11 + parapet_tooth(dx, dz, roll);
            for dy in 1..=h {
                if door && dy <= 4 {
                    continue;
                }
                u.push((
                    dy,
                    if dy >= 7 {
                        brute_timber_mix(dx, dy, dz, roll)
                    } else {
                        bastion_core_mix(dx, dy, dz, roll)
                    },
                ));
            }
            return (floor, u);
        }
        u.push((7, OMat::OakPlanks));
        u.push((8, OMat::Cobblestone));
        if dx == -22 && dz == 22 {
            u.push((1, OMat::IronBlock));
            u.push((2, OMat::Lantern));
        }
        return (floor, u);
    }

    // 6. Sunken Chasm Lava Moat Ring Around Central Keep (no chest/mob positions touch in_moat!).
    if in_moat {
        if (dx + dz).abs() % 3 != 0 {
            u.push((1, OMat::Lava));
        } else {
            u.push((1, OMat::Magma));
        }
        return (floor, u);
    }

    // 7. Monolithic 3-Story Central Hoard Citadel (`cheb <= 10`, Spire up to `dy = 33`!).
    if in_center_keep {
        let tower_wall = cheb == 10;
        let nsew_door = (ax <= 2 && az == 10) || (az <= 2 && ax == 10);
        let bridge_entry = dx == 10 && (8..=10).contains(&dz);
        if tower_wall {
            let rib = ax >= 8 && az >= 8;
            for dy in 1..=24 {
                if (nsew_door && dy <= 5) || (bridge_entry && (11..=14).contains(&dy)) {
                    continue;
                }
                let m = if rib {
                    OMat::Obsidian
                } else if dy == 8 || dy == 16 || dy == 23 {
                    OMat::GildedBlackstone
                } else if (dy == 12 || dy == 20) && (ax <= 3 || az <= 3) {
                    OMat::IronBars
                } else if dy == 15 {
                    OMat::DarkOakLog
                } else {
                    bastion_core_mix(dx, dy, dz, roll)
                };
                u.push((dy, m));
            }
        } else {
            // Stairs 1->9 (dx in -9..=-8, dz in -4..=4).
            if (-9..=-8).contains(&dx) && (-4..=4).contains(&dz) {
                push_range(&mut u, 1, dz + 5, OMat::Obsidian);
            }
            if !((-9..=-8).contains(&dx) && (-4..=3).contains(&dz)) {
                u.push((9, OMat::PolishedDeepslate));
            }
            // Stairs 9->17 (dx in 8..=9, dz in -4..=4).
            if (8..=9).contains(&dx) && (-4..=4).contains(&dz) {
                push_range(&mut u, 10, 14 - dz, OMat::Obsidian);
            }
            if !((8..=9).contains(&dx) && (-3..=4).contains(&dz)) {
                u.push((17, OMat::Obsidian));
            }

            if (6..=7).contains(&ax) && (6..=7).contains(&az) {
                if ax == 6 && az == 6 {
                    u.push((1, OMat::GoldBlock));
                    u.push((2, OMat::IronBars));
                } else {
                    push_range(&mut u, 1, 4, OMat::IronBars);
                }
            }
            if ax == 4 && az == 4 {
                push_range(&mut u, 10, 16, OMat::GildedBlackstone);
            }
            if ax <= 2 && az == 1 {
                u.push((10, OMat::RedCarpet));
            }
            if dx == 0 && (dz == -3 || dz == 3) {
                push_hanging_chandelier(&mut u, 9, 1);
                push_hanging_chandelier(&mut u, 17, 1);
            }
            if ax <= 1 && az <= 1 {
                u.push((18, if dx == 0 && dz == 0 { OMat::AncientDebris } else { OMat::GoldBlock }));
                if dx == 0 && dz == 0 {
                    u.push((19, OMat::GoldBlock));
                    u.push((20, OMat::Glowstone));
                }
            }
        }

        // Crowning Jagged Obsidian, Copper & Gold Bastion Crown (`dy = 24..=33`).
        if cheb <= 9 {
            let step = (cheb - 1).max(0);
            let top = (32 - step).max(25);
            push_range(
                &mut u,
                24,
                top,
                if cheb <= 2 {
                    OMat::GildedBlackstone
                } else if cheb == 5 {
                    OMat::CutCopper
                } else {
                    OMat::Obsidian
                },
            );
            if dx == 0 && dz == 0 {
                u.push((32, OMat::Shroomlight));
                push_brazier_top(&mut u, 33, OMat::GoldBlock, OMat::SoulFire);
            }
        }
        return (floor, u);
    }

    (floor, u)
}

fn plan_hoglin_mineshaft_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Underground Bastion Strip-Mine (half = 25): heavy Overworld timber & cobblestone Bastion ribs
    // bracing branching drifts, double-level hoist cavern, rail tracks & rich ore veins.
    let ax = dx.abs();
    let az = dz.abs();
    let cheb = ax.max(az);
    let mut u = Vec::new();

    let in_cavern = cheb <= 9;
    let in_we_drift = az <= 3 && ax <= 25;
    let in_ns_drift = ax <= 3 && az <= 25;
    let in_nw_gal = (-19..=-11).contains(&dx) && (-19..=-4).contains(&dz);
    let in_ne_gal = (11..=19).contains(&dx) && (-19..=-4).contains(&dz);
    let in_sw_gal = (-19..=-11).contains(&dx) && (4..=18).contains(&dz);
    let in_any_gal = in_nw_gal || in_ne_gal || in_sw_gal;

    if !(in_cavern || in_we_drift || in_ns_drift || in_any_gal) {
        return (OMat::Air, u);
    }

    let floor = if (dx + dz) % 5 == 0 {
        OMat::Blackstone
    } else if (dx + dz) % 3 == 0 {
        OMat::Cobblestone
    } else {
        OMat::CobbledDeepslate
    };

    if in_cavern {
        let is_wall = cheb == 9 && !(ax <= 2 || az <= 2);
        if is_wall {
            push_range(&mut u, 1, 13, bastion_core_mix(dx, 4, dz, roll));
            return (floor, u);
        }
        if cheb == 9 && (ax <= 2 || az <= 2) {
            push_range(&mut u, 5, 13, OMat::CobbledDeepslate);
            if ax == 2 || az == 2 {
                push_range(&mut u, 1, 4, OMat::DarkOakLog);
            }
            return (floor, u);
        }

        u.push((13, OMat::CobbledDeepslate));
        if ax <= 1 && az <= 1 {
            if ax == 1 && az == 1 {
                push_range(&mut u, 1, 12, OMat::OakLog);
            } else if dx == 0 && dz == 0 {
                push_range(&mut u, 7, 12, OMat::Chain);
                u.push((6, OMat::RawGoldBlock));
            } else {
                u.push((12, OMat::DarkOakLog));
            }
            return (floor, u);
        }

        if dx == -8 && (-3..=3).contains(&dz) {
            push_range(&mut u, 1, dz + 4, OMat::OakPlanks); // climbs to dy = 7
        }
        if (4..=8).contains(&cheb) && !(dx == -8 && (-3..=2).contains(&dz)) {
            u.push((7, OMat::SprucePlanks));
            if cheb == 4 && (ax == 4 || az == 4) {
                u.push((8, OMat::OakFence));
                if ax == az {
                    u.push((9, OMat::Lantern));
                }
            }
        }
        if (ax == 6 || az == 6) && ax == az {
            push_range(&mut u, 1, 6, OMat::DarkOakLog);
        }
        return (floor, u);
    }

    let open_nw_door = dz == -3 && (-16..=-14).contains(&dx);
    let open_ne_door = dz == -3 && (14..=16).contains(&dx);
    let open_sw_door = dz == 3 && (-16..=-14).contains(&dx);
    let gal_wall = (in_nw_gal && (dx == -19 || dx == -11 || dz == -19))
        || (in_ne_gal && (dx == 11 || dx == 19 || dz == -19))
        || (in_sw_gal && (dx == -19 || dx == -11 || dz == 18));
    let drift_wall = !in_any_gal
        && ((in_we_drift && (az == 3 || ax == 25) && !open_nw_door && !open_ne_door && !open_sw_door)
            || (in_ns_drift && (ax == 3 || az == 25)));

    if gal_wall || drift_wall {
        for dy in 1..=7 {
            let ore_slot = (dy == 2 || dy == 3) && (dx * 7 + dz * 13 + (roll as i32)).rem_euclid(5) == 0;
            let mat = if ore_slot {
                match (roll ^ (dy as u64)) % 6 {
                    0 | 1 => OMat::DeepslateIronOre,
                    2 => OMat::NetherGoldOre,
                    3 => OMat::DeepslateGoldOre,
                    4 => OMat::CoalBlock,
                    _ => OMat::AncientDebris,
                }
            } else {
                industrial_smelt_mix(dx, dy, dz, roll)
            };
            u.push((dy, mat));
        }
        return (floor, u);
    }

    u.push((7, OMat::CobbledDeepslate));
    if (in_we_drift && dx % 4 == 0 && az <= 2 && !in_any_gal)
        || (in_ns_drift && dz % 4 == 0 && ax <= 2)
    {
        if (in_we_drift && az == 2) || (in_ns_drift && ax == 2) {
            push_range(&mut u, 1, 5, OMat::OakLog);
        }
        u.push((6, if ax == 0 || dz == 0 { OMat::Shroomlight } else { OMat::OakPlanks }));
    }
    if (in_ns_drift && dx == 0 && (10..=23).contains(&az))
        || (in_we_drift && dz == 0 && (10..=23).contains(&ax))
    {
        u.push((1, OMat::Rail));
    }

    (floor, u)
}

#[inline]
fn burrow_lobe_contains(dx: i32, dz: i32) -> bool {
    let r0 = dx * dx + dz * dz <= 121;
    let r1 = (dx + 13) * (dx + 13) + (dz - 6) * (dz - 6) <= 64;
    let r2 = (dx - 13) * (dx - 13) + (dz + 6) * (dz + 6) <= 64;
    let r3 = dx * dx + (dz + 16) * (dz + 16) <= 49;
    r0 || r1 || r2 || r3
}

fn plan_sunken_burrow_vault_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Underground Hoglin Burrow Vault (half = 24): multi-lobed subterranean warren braced
    // clumsily with oak log bastion arches, mossy cobble rings, raised sleeping deck & feed hoard!
    let mut u = Vec::new();
    if !burrow_lobe_contains(dx, dz) {
        return (OMat::Air, u);
    }

    let is_wall = !burrow_lobe_contains(dx + 1, dz)
        || !burrow_lobe_contains(dx - 1, dz)
        || !burrow_lobe_contains(dx, dz + 1)
        || !burrow_lobe_contains(dx, dz - 1);

    let floor = if (dx + dz) % 4 == 0 {
        OMat::CrimsonNylium
    } else if roll % 3 == 0 {
        OMat::MossyCobblestone
    } else {
        OMat::CoarseDirt
    };

    let roof_y = if dx * dx + dz * dz <= 64 { 10 } else { 8 };

    if is_wall {
        for dy in 1..=10 {
            u.push((
                dy,
                if dy % 4 == 0 {
                    OMat::OakLog
                } else {
                    overworld_patch_mix(dx, dy, dz, roll)
                },
            ));
        }
        return (floor, u);
    }

    push_range(&mut u, roof_y - 1, roof_y, OMat::Blackstone);

    if dx == 0 && dz == 0 {
        u.push((1, OMat::Cobblestone));
        u.push((2, OMat::Campfire));
    } else if (dx == -6 || dx == 6) && dz == 0 {
        push_range(&mut u, 1, roof_y - 1, OMat::DarkOakLog);
    } else if (-17..=-14).contains(&dx) && (4..=8).contains(&dz) {
        u.push((1, OMat::NetherWartBlock));
    } else if (14..=17).contains(&dx) && (-8..=-4).contains(&dz) {
        u.push((1, if (dx + dz) % 2 == 0 { OMat::HayBlock } else { OMat::BrownWool }));
    } else if (dx == -13 && dz == 6) || (dx == 13 && dz == -6) || (dx == 0 && dz == -16) {
        push_hanging_chandelier(&mut u, roof_y - 1, 1);
    }

    (floor, u)
}

fn plan_subterranean_magma_cistern_col(
    dx: i32,
    dz: i32,
    roll: u64,
) -> (OMat, Vec<(i32, OMat)>) {
    // Deep Geothermal Copper-and-Obsidian Siphon (half = 25): tiered Bastion underground cauldron
    // fitted with Overworld copper siphon pipes, deepslate arches & iron pumping gallery!
    let ax = dx.abs();
    let az = dz.abs();
    let r_sq = dx * dx + dz * dz;
    let mut u = Vec::new();

    let in_cistern = r_sq <= 256; // r <= 16
    let in_pump = (11..=23).contains(&dx) && (-9..=9).contains(&dz);
    if !(in_cistern || in_pump) {
        return (OMat::Air, u);
    }

    let in_pool = in_cistern && (36..=169).contains(&r_sq) && ax > 2 && az > 2;
    let floor = if in_pool || (ax <= 2 && az <= 2) {
        OMat::Obsidian
    } else {
        industrial_smelt_mix(dx, 0, dz, roll)
    };

    let is_wall = (!in_pump && r_sq >= 225)
        || (in_pump && (dx == 23 || az == 9 || (dx == 11 && az > 3)));
    if is_wall {
        push_range(&mut u, 1, 13, industrial_smelt_mix(dx, 5, dz, roll));
        return (floor, u);
    }

    let r = (r_sq as f64).sqrt().floor() as i32;
    let roof_y = if in_pump { 10 } else { (14 - (r / 4)).clamp(10, 14) };
    push_range(&mut u, roof_y - 1, roof_y, OMat::CobbledDeepslate);

    if in_pump {
        if dx == 16 && dz == 0 {
            push_range(&mut u, 1, roof_y - 1, OMat::CutCopper);
        } else if dx == 21 && az == 4 {
            u.push((1, OMat::BlastFurnace));
            u.push((2, OMat::CopperBlock));
            u.push((3, OMat::SoulLantern));
        } else if dx == 16 && (dz == -3 || dz == 3) {
            push_hanging_chandelier(&mut u, roof_y - 1, 1);
        }
        return (floor, u);
    }

    if ax <= 2 && az <= 2 {
        if ax <= 1 && az <= 1 {
            push_range(&mut u, 1, roof_y - 1, OMat::CryingObsidian);
            if dx == 0 && dz == 0 {
                u.push((roof_y - 3, OMat::Shroomlight));
            }
        } else {
            u.push((1, OMat::GildedBlackstone));
        }
    } else if in_pool {
        u.push((1, OMat::Lava));
    }

    (floor, u)
}

fn plan_plunder_caravan_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Roadside Bastion Waystation & Plundered Convoy (half = 27, height up to dy = 18):
    // Crude Overworld-stone Bastion checkpoint arch towering asymmetrically over the trail,
    // flanked by 3 oversized armored Hoglin Supply Wagons & guard lean-to camp!
    let mut u = Vec::new();
    let in_toll_tower = (-11..=-3).contains(&dx) && (-13..=-4).contains(&dz);
    if dz.abs() > 12 && !in_toll_tower {
        return (OMat::Air, u);
    }

    let on_road = dz.abs() <= 4;
    let floor = if in_toll_tower {
        bastion_core_mix(dx, 0, dz, roll)
    } else if on_road {
        if (dx + dz) % 3 == 0 { OMat::Cobblestone } else { OMat::CoarseDirt }
    } else {
        overworld_patch_mix(dx, 0, dz, roll)
    };

    // North-Side Bastion Toll-Gatehouse Straddling the Convoy Road (-11..=-3, -13..=-4, height 17).
    if in_toll_tower {
        let wall = dx == -11 || dx == -3 || dz == -13 || dz == -4;
        let south_door = dz == -4 && (-8..=-6).contains(&dx);
        let top_h = 16 + parapet_tooth(dx, dz, roll);
        if wall {
            for dy in 1..=top_h {
                if south_door && dy <= 4 {
                    continue;
                }
                u.push((
                    dy,
                    if dy >= 10 {
                        brute_timber_mix(dx, dy, dz, roll)
                    } else {
                        bastion_core_mix(dx, dy, dz, roll)
                    },
                ));
            }
            return (floor, u);
        }
        u.push((7, OMat::OakPlanks));
        u.push((13, OMat::DarkOakPlanks));
        u.push((14, crude_roof_cap(dx, dz, roll)));
        return (floor, u);
    }

    // 3 Heavy Armored Plunder Wagons Strung Unevenly Across the Trail!
    for (sx, sz, canopy) in [
        (-19, 1, OMat::BrownWool),
        (2, 2, OMat::RedWool),
        (19, -2, OMat::WhiteWool),
    ] {
        let ldx = dx - sx;
        let ldz = dz - sz;
        if (-4..=4).contains(&ldx) && (-2..=2).contains(&ldz) {
            if ldx == -4 && ldz == 0 {
                u.push((1, OMat::OakLog));
                u.push((2, OMat::OakPlanks));
                return (floor, u);
            }
            if (ldx == -3 || ldx == 3) && ldz.abs() == 2 {
                u.push((1, OMat::DarkOakLog));
            }
            u.push((2, OMat::SprucePlanks));
            if ldx == -4 && ldz.abs() <= 1 {
                u.push((3, OMat::DarkOakPlanks));
            }
            if ldz.abs() == 2 && (-3..=3).contains(&ldx) {
                let post = ldx == -3 || ldx == 3 || ldx == 0;
                u.push((3, if post { OMat::OakLog } else { OMat::OakFence }));
                u.push((4, if post { OMat::OakLog } else { canopy }));
                u.push((5, canopy));
            } else if (-3..=3).contains(&ldx) && ldz.abs() <= 1 {
                u.push((5, canopy));
                if ldz == 0 {
                    u.push((6, canopy));
                }
            }
            return (floor, u);
        }
    }

    if dx == -8 && dz == 7 {
        u.push((1, OMat::Cobblestone));
        u.push((2, OMat::Campfire));
    } else if dx == 10 && dz == -8 {
        push_range(&mut u, 1, 6, OMat::DarkOakLog);
        u.push((7, OMat::Lantern));
    } else if (dx == 8 && dz == 8) || (dx == -12 && dz == 8) {
        u.push((1, OMat::HayBlock));
    } else if dx == 12 && dz == 8 {
        u.push((1, OMat::Barrel));
    }

    (floor, u)
}

fn plan_stepped_nether_ziggurat_col(
    dx: i32,
    dz: i32,
    roll: u64,
) -> (OMat, Vec<(i32, OMat)>) {
    // Overworld-Patched Tusk Bastion Ziggurat (High-Value, half = 26, up to dy = 28):
    // Asymmetric 4-tier Bastion temple pyramid clumsily buttressed with mossy stone, bricks,
    // NW overhanging timber shrine loft & sweeping giant bone+gold Tusk Horns!
    let ax = dx.abs();
    let az = dz.abs();
    let cheb = ax.max(az);
    let mut u = Vec::new();

    if cheb > 24 {
        return (OMat::Air, u);
    }

    let floor = if cheb <= 10 || ax <= 2 || az <= 2 {
        if (dx + dz) % 4 == 0 { OMat::GildedBlackstone } else { OMat::PolishedBricks }
    } else {
        bastion_core_mix(dx, 0, dz, roll)
    };

    // Extra asymmetric NW Shrine Balcony Wing (`dx <= -9 && dz <= -9 && cheb <= 18`).
    let nw_loft = dx <= -9 && dz <= -9 && cheb <= 17;
    let tier_h = if cheb <= 8 {
        16
    } else if cheb <= 13 {
        12
    } else if cheb <= 18 {
        8 + if nw_loft { 2 } else { 0 }
    } else {
        4
    };

    let in_ew_tunnel = az <= 2;
    let in_crypt_room = cheb <= 10 && !(ax == 10 && az > 2);
    let on_ns_stairs = ax <= 2 && dz.abs() >= 9 && (9..=24).contains(&cheb);

    if in_ew_tunnel {
        if cheb >= 19 {
            if az == 2 {
                push_range(&mut u, 1, 5, bastion_core_mix(dx, 4, dz, roll));
            } else {
                push_range(&mut u, 5, 6, bastion_core_mix(dx, 5, dz, roll));
            }
        } else {
            push_range(&mut u, 6, tier_h.max(6), bastion_core_mix(dx, 7, dz, roll));
        }
    } else if on_ns_stairs {
        let stair_top = 25 - cheb;
        let start_y = if cheb <= 10 { 6 } else { 1 };
        push_range(&mut u, start_y, stair_top.max(start_y), OMat::MossyStoneBricks);
    } else if in_crypt_room {
        push_range(&mut u, 6, tier_h, bastion_core_mix(dx, 8, dz, roll));
        if dx == 0 && dz == 0 {
            u.push((1, OMat::GoldBlock));
            u.push((2, OMat::CryingObsidian));
            u.push((3, OMat::SoulLantern));
        } else if ax == 5 && az == 5 {
            push_range(&mut u, 1, 5, OMat::GildedBlackstone);
        }
    } else {
        for dy in 1..=tier_h {
            let m = if dy == 4 || dy == 8 || dy == 12 {
                OMat::GildedBlackstone
            } else if nw_loft && dy >= 8 {
                brute_timber_mix(dx, dy, dz, roll)
            } else {
                overworld_patch_mix(dx, dy, dz, roll)
            };
            u.push((dy, m));
        }
    }

    if dz == 0 && ax == 6 {
        push_range(&mut u, 17, 22, OMat::BoneBlock);
    } else if dz == 0 && ax == 5 {
        push_range(&mut u, 22, 27, OMat::BoneBlock);
        u.push((28, OMat::SoulFire));
    } else if dx == 0 && dz == 0 {
        u.push((17, OMat::Obsidian));
        u.push((18, OMat::AncientDebris));
        u.push((19, OMat::SoulCampfire));
    } else if ax == 7 && az == 7 {
        u.push((17, OMat::ChiseledBlackstone));
        u.push((18, OMat::SoulLantern));
    }

    (floor, u)
}

fn plan_tusk_siege_dam_col(dx: i32, dz: i32, roll: u64) -> (OMat, Vec<(i32, OMat)>) {
    // Bastion Siege-Works & Breaching Ramparts (half = 27, height up to dy = 22):
    // Heavy crescent Bastion fortification plugged together with oak logs, cobblestone & iron,
    // featuring towering corner artillery pylons, giant Trebuchet & roofed Battering-Ram bunker!
    let r_sq = dx * dx + dz * dz;
    let mut u = Vec::new();
    if r_sq > 676 || (dx >= 5 && dz >= 5) {
        return (OMat::Air, u);
    }

    let floor = if (-11..=-2).contains(&dx) && (-8..=5).contains(&dz)
        || (3..=17).contains(&dx) && (-4..=4).contains(&dz)
    {
        OMat::Cobblestone
    } else {
        overworld_patch_mix(dx, 0, dz, roll)
    };

    // 1. Thick Battered Crescent Bastion Siege Rampart + Towering Torch Bastion Pylons (`dy = 15`).
    if r_sq >= 529 && !(dx >= 2 && dz >= 2) {
        if (dx - 16).abs() <= 1 && (dz + 18).abs() <= 1 {
            push_range(&mut u, 1, 14, bastion_core_mix(dx, 6, dz, roll));
            if dx == 16 && dz == -18 {
                push_brazier_top(&mut u, 15, OMat::Obsidian, OMat::Campfire);
            }
        } else if (dx + 18).abs() <= 1 && (dz - 16).abs() <= 1 {
            push_range(&mut u, 1, 16, bastion_core_mix(dx, 7, dz, roll));
            if dx == -18 && dz == 16 {
                push_brazier_top(&mut u, 17, OMat::Obsidian, OMat::Campfire);
            }
        } else {
            let h = 6 + parapet_tooth(dx, dz, roll);
            for dy in 1..=h {
                u.push((
                    dy,
                    if dy <= 4 {
                        bastion_core_mix(dx, dy, dz, roll)
                    } else {
                        OMat::DarkOakLog
                    },
                ));
            }
        }
        return (floor, u);
    }

    // 2. Giant Counterweight Timber-and-Iron Siege Trebuchet ((-10..=-5, -6..=4)).
    if (-10..=-5).contains(&dx) && (-6..=4).contains(&dz) {
        if (dx == -10 || dx == -5) && (-5..=3).contains(&dz) {
            u.push((1, OMat::Cobblestone));
            if dz == -2 {
                push_range(&mut u, 2, 11, OMat::DarkOakLog);
            }
        }
        if dz == -2 {
            push_range(&mut u, 7, 11, OMat::OakLog);
        }
        if (-8..=-7).contains(&dx) && (-6..=4).contains(&dz) {
            u.push((1, OMat::OakPlanks));
            if (-2..=4).contains(&dz) {
                let y = 7 + ((dz + 2) / 2);
                u.push((y, OMat::DarkOakLog));
                if dz == 0 || dz == 2 || dz == 4 {
                    u.push((y - 1, OMat::DarkOakLog));
                }
                if dz == 4 {
                    u.push((11, OMat::Magma));
                    u.push((12, OMat::CoalBlock));
                }
            }
        }
        return (floor, u);
    }

    // 3. Chained Armored Iron-Capped Battering Ram Pavilion ((4..=16, -4..=4)).
    if (4..=16).contains(&dx) && (-4..=4).contains(&dz) {
        let on_trestle = (dx == 5 || dx == 15) && dz.abs() == 4;
        if on_trestle {
            push_range(&mut u, 1, 7, bastion_core_mix(dx, 3, dz, roll));
        }
        if (dx == 5 || dx == 15) && dz.abs() <= 4 {
            u.push((7, OMat::DarkOakLog));
        }
        if (5..=15).contains(&dx) && dz == 0 {
            u.push((7, OMat::DarkOakLog));
            if dx == 7 || dx == 12 {
                u.push((6, OMat::Chain));
                u.push((5, OMat::Chain));
                u.push((4, OMat::Chain));
            }
        }
        if (4..=15).contains(&dx) && dz.abs() <= 2 {
            u.push((8, crude_roof_cap(dx, dz, roll)));
        }
        if dz == 0 && (5..=15).contains(&dx) {
            u.push((3, if dx == 15 { OMat::IronBlock } else { OMat::StrippedOakLog }));
        }
        return (floor, u);
    }

    // 4. NW Siege-Smith Bunker (-17..=-10, -17..=-10, dy = 7) & SW Powder Keep (-17..=-9, 8..=16, dy = 7).
    if (-17..=-10).contains(&dx) && (-17..=-10).contains(&dz) {
        let wall = dx == -17 || dx == -10 || dz == -17 || dz == -10;
        let door = dx == -10 && (-15..=-12).contains(&dz);
        if wall && !door {
            push_range(&mut u, 1, 5, bastion_core_mix(dx, 2, dz, roll));
        }
        u.push((6, OMat::DarkOakPlanks));
        u.push((7, crude_roof_cap(dx, dz, roll)));
        return (floor, u);
    }
    if (-17..=-9).contains(&dx) && (8..=16).contains(&dz) {
        let wall = dx == -17 || dx == -9 || dz == 8 || dz == 16;
        let door = dx == -9 && (11..=13).contains(&dz);
        if wall && !door {
            push_range(&mut u, 1, 5, overworld_patch_mix(dx, 3, dz, roll));
        }
        u.push((6, OMat::Obsidian));
        u.push((7, OMat::CutCopper));
        if dx == -15 && dz == 14 {
            u.push((1, OMat::Tnt));
        }
        return (floor, u);
    }
    if (3..=13).contains(&dx) && (-16..=-11).contains(&dz) {
        if (dx == 5 || dx == 11) && (-15..=-12).contains(&dz) {
            push_range(&mut u, 1, 2, OMat::OakLog);
        }
    }

    (floor, u)
}

#[allow(clippy::too_many_arguments)]
fn build_outpost_structure(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    state: &mut RiftState,
    cx: i32,
    floor_y: i32,
    cz: i32,
    kind: OutpostKind,
    flavor: NetherFlavor,
    roll: u64,
) {
    let Some(blackstone) = host.block_state_id("minecraft:blackstone") else {
        return;
    };
    let resolve = |id: &str, fallback: BlockState| host.block_state_id(id).unwrap_or(fallback);
    let iron_bars = resolve("minecraft:iron_bars", blackstone);
    // Minecraft 1.21.9+ / 26.3 renamed chain -> iron_chain; try iron_chain first so it never degrades to a blackstone cube!
    let chain = host
        .block_state_id("minecraft:iron_chain")
        .or_else(|| host.block_state_id("minecraft:chain"))
        .unwrap_or(iron_bars);

    let palette = vec![
        resolve("minecraft:air", blackstone),                              // 0 Air
        blackstone,                                                        // 1 Blackstone
        resolve("minecraft:polished_blackstone_bricks", blackstone),       // 2 PolishedBricks
        resolve("minecraft:cracked_polished_blackstone_bricks", blackstone), // 3 CrackedBricks
        resolve("minecraft:chiseled_polished_blackstone", blackstone),     // 4 ChiseledBlackstone
        resolve("minecraft:gilded_blackstone", blackstone),                // 5 GildedBlackstone
        resolve("minecraft:obsidian", blackstone),                         // 6 Obsidian
        resolve("minecraft:crying_obsidian", blackstone),                  // 7 CryingObsidian
        resolve("minecraft:basalt", blackstone),                           // 8 Basalt
        resolve("minecraft:polished_basalt", blackstone),                  // 9 PolishedBasalt
        resolve("minecraft:red_nether_bricks", blackstone),                // 10 RedNetherBricks
        resolve("minecraft:nether_bricks", blackstone),                    // 11 NetherBricks
        resolve("minecraft:crimson_stem", blackstone),                     // 12 CrimsonStem
        resolve("minecraft:stripped_crimson_stem", blackstone),            // 13 StrippedCrimsonStem
        resolve("minecraft:crimson_planks", blackstone),                   // 14 CrimsonPlanks
        resolve("minecraft:crimson_fence", blackstone),                    // 15 CrimsonFence
        resolve("minecraft:soul_soil", blackstone),                        // 16 SoulSoil
        resolve("minecraft:soul_sand", blackstone),                        // 17 SoulSand
        resolve("minecraft:magma_block", blackstone),                      // 18 Magma
        resolve("minecraft:shroomlight", blackstone),                      // 19 Shroomlight
        resolve("minecraft:nether_wart_block", blackstone),                // 20 NetherWartBlock
        iron_bars,                                                         // 21 IronBars
        chain,                                                             // 22 Chain
        resolve("minecraft:campfire", blackstone),                         // 23 Campfire
        resolve("minecraft:soul_campfire", blackstone),                    // 24 SoulCampfire
        resolve("minecraft:soul_fire", blackstone),                        // 25 SoulFire
        resolve("minecraft:gold_block", blackstone),                       // 26 GoldBlock
        resolve("minecraft:iron_block", blackstone),                       // 27 IronBlock
        resolve("minecraft:ancient_debris", blackstone),                   // 28 AncientDebris
        resolve("minecraft:lava", blackstone),                             // 29 Lava
        resolve("minecraft:soul_lantern", blackstone),                     // 30 SoulLantern
        resolve("minecraft:hay_block", blackstone),                        // 31 HayBlock
        resolve("minecraft:warped_stem", blackstone),                      // 32 WarpedStem
        resolve("minecraft:stripped_warped_stem", blackstone),             // 33 StrippedWarpedStem
        resolve("minecraft:warped_planks", blackstone),                    // 34 WarpedPlanks
        resolve("minecraft:warped_fence", blackstone),                     // 35 WarpedFence
        resolve("minecraft:warped_wart_block", blackstone),                // 36 WarpedWartBlock
        resolve("minecraft:bone_block", blackstone),                       // 37 BoneBlock
        resolve("minecraft:deepslate_bricks", blackstone),                 // 38 DeepslateBricks
        resolve("minecraft:polished_deepslate", blackstone),               // 39 PolishedDeepslate
        resolve("minecraft:smooth_basalt", blackstone),                    // 40 SmoothBasalt
        resolve("minecraft:glowstone", blackstone),                        // 41 Glowstone
        resolve("minecraft:cobblestone", blackstone),                      // 42 Cobblestone
        resolve("minecraft:mossy_cobblestone", blackstone),                // 43 MossyCobblestone
        resolve("minecraft:stone_bricks", blackstone),                     // 44 StoneBricks
        resolve("minecraft:cracked_stone_bricks", blackstone),             // 45 CrackedStoneBricks
        resolve("minecraft:mossy_stone_bricks", blackstone),               // 46 MossyStoneBricks
        resolve("minecraft:cobbled_deepslate", blackstone),                // 47 CobbledDeepslate
        resolve("minecraft:oak_log", blackstone),                          // 48 OakLog
        resolve("minecraft:stripped_oak_log", blackstone),                 // 49 StrippedOakLog
        resolve("minecraft:oak_planks", blackstone),                       // 50 OakPlanks
        resolve("minecraft:oak_fence", blackstone),                        // 51 OakFence
        resolve("minecraft:dark_oak_log", blackstone),                     // 52 DarkOakLog
        resolve("minecraft:dark_oak_planks", blackstone),                  // 53 DarkOakPlanks
        resolve("minecraft:dark_oak_fence", blackstone),                   // 54 DarkOakFence
        resolve("minecraft:coarse_dirt", blackstone),                      // 55 CoarseDirt
        resolve("minecraft:lantern", blackstone),                          // 56 Lantern
        resolve("minecraft:red_wool", blackstone),                         // 57 RedWool
        resolve("minecraft:brown_wool", blackstone),                       // 58 BrownWool
        resolve("minecraft:red_carpet", blackstone),                       // 59 RedCarpet
        resolve("minecraft:copper_block", blackstone),                     // 60 CopperBlock
        resolve("minecraft:raw_iron_block", blackstone),                   // 61 RawIronBlock
        resolve("minecraft:raw_gold_block", blackstone),                   // 62 RawGoldBlock
        resolve("minecraft:coal_block", blackstone),                       // 63 CoalBlock
        resolve("minecraft:blast_furnace", blackstone),                    // 64 BlastFurnace
        resolve("minecraft:smoker", blackstone),                           // 65 Smoker
        resolve("minecraft:composter", blackstone),                        // 66 Composter
        resolve("minecraft:barrel", blackstone),                           // 67 Barrel
        resolve("minecraft:anvil", blackstone),                            // 68 Anvil
        resolve("minecraft:smithing_table", blackstone),                   // 69 SmithingTable
        resolve("minecraft:grindstone", blackstone),                       // 70 Grindstone
        resolve("minecraft:rail", blackstone),                             // 71 Rail
        resolve("minecraft:nether_gold_ore", blackstone),                  // 72 NetherGoldOre
        resolve("minecraft:deepslate_iron_ore", blackstone),               // 73 DeepslateIronOre
        resolve("minecraft:deepslate_gold_ore", blackstone),               // 74 DeepslateGoldOre
        resolve("minecraft:tnt", blackstone),                              // 75 Tnt
        resolve("minecraft:white_wool", blackstone),                       // 76 WhiteWool
        resolve("minecraft:torch", blackstone),                            // 77 Torch
        resolve("minecraft:soul_torch", blackstone),                       // 78 SoulTorch
        resolve("minecraft:crimson_nylium", blackstone),                   // 79 CrimsonNylium
        resolve("minecraft:bricks", blackstone),                           // 80 Bricks
        resolve("minecraft:cut_copper", blackstone),                       // 81 CutCopper
        resolve("minecraft:oxidized_cut_copper", blackstone),              // 82 OxidizedCutCopper
        resolve("minecraft:spruce_log", blackstone),                       // 83 SpruceLog
        resolve("minecraft:spruce_planks", blackstone),                    // 84 SprucePlanks
        resolve("minecraft:spruce_fence", blackstone),                     // 85 SpruceFence
        resolve("minecraft:polished_blackstone", blackstone),              // 86 PolishedBlackstone
        resolve("minecraft:terracotta", blackstone),                       // 87 Terracotta
        resolve("minecraft:mud_bricks", blackstone),                       // 88 MudBricks
    ];

    let half = outpost_half_extent(kind);
    let skirt = if kind.is_underground() { half } else { half + 2 };
    let mut runs: Vec<BlockRun> = Vec::with_capacity(4096);

    for dx in -skirt..=skirt {
        for dz in -skirt..=skirt {
            let x = cx + dx;
            let z = cz + dz;
            if !ow.is_loaded(host, [x, 64, z]) {
                continue;
            }
            let ax = dx.abs();
            let az = dz.abs();
            let cheb = ax.max(az);
            let col_roll = spatial_hash(x, floor_y, z, roll);

            if kind.is_underground() {
                let (floor_mat, upper) = plan_outpost_column(kind, dx, dz, col_roll);
                if floor_mat == OMat::Air && upper.is_empty() {
                    continue;
                }
                // Stabilize floor below ravines (only fill voids right under the tunnel floor).
                let mut down_y = floor_y;
                for y in ((floor_y - 6).max(OVERWORLD_MIN_Y + 2)..floor_y).rev() {
                    let b = ow.block(host, [x, y, z]).map(|k| k.id(host)).unwrap_or_default();
                    if !is_fillable_terrain_void(strip_ns(&b)) {
                        break;
                    }
                    down_y = y;
                }
                if down_y < floor_y {
                    runs.push(BlockRun {
                        x,
                        z,
                        y: down_y,
                        height: (floor_y - down_y) as u32,
                        surface: None,
                        block: OMat::CobbledDeepslate as u32,
                        only: None,
                    });
                }
                runs.push(BlockRun {
                    x,
                    z,
                    y: floor_y,
                    height: 1,
                    surface: None,
                    block: floor_mat as u32,
                    only: None,
                });
                let roof_dy = upper.iter().map(|(y, _)| *y).max().unwrap_or(0);
                if roof_dy > 1 {
                    runs.push(BlockRun {
                        x,
                        z,
                        y: floor_y + 1,
                        height: (roof_dy - 1) as u32,
                        surface: None,
                        block: OMat::Air as u32,
                        only: None,
                    });
                }
                for (dy, mat) in upper {
                    let ty = floor_y + dy;
                    if ty >= OVERWORLD_MIN_Y + 2 && ty <= OVERWORLD_MAX_Y - 1 {
                        runs.push(BlockRun {
                            x,
                            z,
                            y: ty,
                            height: 1,
                            surface: None,
                            block: mat as u32,
                            only: None,
                        });
                    }
                }
                continue;
            }

            if cheb > half {
                // Organic edge approach stepping only on cardinal axes when center building touches border.
                continue;
            }

            let (floor_mat, upper) = plan_outpost_column(kind, dx, dz, col_roll);
            if floor_mat == OMat::Air && upper.is_empty() {
                continue;
            }

            let top_existing = host
                .surface_heights(OVERWORLD, &[(x, z)], Heightmap::WorldSurface)
                .ok()
                .and_then(|hs| hs.first().copied().flatten())
                .unwrap_or(floor_y + 10)
                .clamp(floor_y, OVERWORLD_MAX_Y - 2);

            let mut down_y = floor_y;
            for y in ((floor_y - 48).max(OVERWORLD_MIN_Y + 2)..floor_y).rev() {
                let b = ow.block(host, [x, y, z]).map(|k| k.id(host)).unwrap_or_default();
                if !is_fillable_terrain_void(strip_ns(&b)) {
                    break;
                }
                down_y = y;
            }
            if down_y < floor_y {
                runs.push(BlockRun {
                    x,
                    z,
                    y: down_y,
                    height: (floor_y - down_y) as u32,
                    surface: None,
                    block: if col_roll % 3 == 0 {
                        OMat::Cobblestone as u32
                    } else {
                        OMat::Blackstone as u32
                    },
                    only: None,
                });
            }

            runs.push(BlockRun {
                x,
                z,
                y: floor_y,
                height: 1,
                surface: None,
                block: floor_mat as u32,
                only: None,
            });
            let clear_top = (floor_y + 32)
                .max(top_existing + 2)
                .min(OVERWORLD_MAX_Y - 1);
            if clear_top > floor_y {
                runs.push(BlockRun {
                    x,
                    z,
                    y: floor_y + 1,
                    height: (clear_top - floor_y) as u32,
                    surface: None,
                    block: OMat::Air as u32,
                    only: None,
                });
            }
            for (dy, mat) in upper {
                let ty = floor_y + dy;
                if ty <= OVERWORLD_MAX_Y - 1 {
                    runs.push(BlockRun {
                        x,
                        z,
                        y: ty,
                        height: 1,
                        surface: None,
                        block: mat as u32,
                        only: None,
                    });
                }
            }
        }
    }

    let edit = BlockEdit {
        palette,
        filters: Vec::new(),
        runs,
    };
    let _ = host.edit_blocks(OVERWORLD, &edit);

    place_outpost_details_and_chests(host, ow, cx, floor_y, cz, kind, roll);

    if !kind.is_underground() {
        for x in ((cx - half - 4)..=(cx + half + 4)).step_by(4) {
            for z in ((cz - half - 4)..=(cz + half + 4)).step_by(4) {
                if state.mark_quart_corrupted([x, floor_y, z]) {
                    paint_biome_column(ow, host, x, z, flavor);
                }
                let qx = (x >> 2) << 2;
                let qz = (z >> 2) << 2;
                for sx in qx..qx + 4 {
                    for sz in qz..qz + 4 {
                        let sdx = (sx - cx).abs();
                        let sdz = (sz - cz).abs();
                        if (sdx > half - 2 || sdz > half - 2)
                            && state.pending_frontier_columns.len() < 4096
                        {
                            state.pending_frontier_columns.push_back([sx, sz]);
                        }
                    }
                }
            }
        }
    }

    spawn_outpost_garrison(host, state, cx, floor_y, cz, kind, roll);
}

fn place_chest_with_loot(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    pos: [i32; 3],
    table: &str,
    seed: i64,
) {
    let Some(chest) = host.block_state_id("minecraft:chest") else {
        return;
    };
    if !ow.is_loaded(host, pos) {
        return;
    }
    if ow
        .set_block(host, pos, chest, BlockUpdateFlags::CLIENTS)
        .unwrap_or(false)
        && let Some(be) = host.block_entity(ow, pos)
    {
        let mut data = Compound::new();
        data.insert("LootTable".into(), Tag::String(table.into()));
        data.insert("LootTableSeed".into(), Tag::Long(seed));
        let _ = be.merge_data(host, data);
    }
}

fn place_block_if_loaded(host: &mut dyn ServerHost, ow: LevelRef, pos: [i32; 3], id: &str) {
    if ow.is_loaded(host, pos)
        && let Some(st) = host.block_state_id(id)
    {
        let _ = ow.set_block(host, pos, st, BlockUpdateFlags::CLIENTS);
    }
}

pub(crate) fn outpost_chest_specs(
    kind: OutpostKind,
) -> &'static [([i32; 3], bool, &'static str, u64)] {
    match kind {
        OutpostKind::HoglinVillage => &[
            ([-18, 9, -19], true, "minecraft:chests/bastion_hoglin_stable", 0x1101),
            ([1, 9, -20], true, "minecraft:chests/bastion_hoglin_stable", 0x1102),
            ([-16, 1, -21], true, "minecraft:chests/bastion_hoglin_stable", 0x1103),
            ([15, 9, -14], false, "minecraft:chests/bastion_hoglin_stable", 0x1104),
            ([14, 1, -14], false, "minecraft:chests/bastion_hoglin_stable", 0x1105),
            ([-12, 1, 14], false, "minecraft:chests/bastion_hoglin_stable", 0x1106),
        ],
        OutpostKind::InfernalFoundry => &[
            ([-15, 1, 20], true, "minecraft:chests/nether_bridge", 0x2201),
            ([-18, 1, 20], true, "minecraft:chests/nether_bridge", 0x2202),
            ([2, 11, -1], true, "minecraft:chests/nether_bridge", 0x2203),
            ([-21, 11, -19], false, "minecraft:chests/bastion_other", 0x2204),
            ([14, 11, -14], false, "minecraft:chests/bastion_other", 0x2205),
            ([-12, 1, -4], false, "minecraft:chests/bastion_other", 0x2206),
            ([15, 1, 15], false, "minecraft:chests/nether_bridge", 0x2207),
        ],
        OutpostKind::SiegeWatchtower => &[
            ([15, 16, -15], true, "minecraft:chests/bastion_other", 0x3301),
            ([15, 9, -15], true, "minecraft:chests/bastion_other", 0x3302),
            ([-17, 16, -16], true, "minecraft:chests/bastion_other", 0x3303),
            ([-17, 9, -8], false, "minecraft:chests/bastion_other", 0x3304),
            ([-15, 1, -19], false, "minecraft:chests/bastion_hoglin_stable", 0x3305),
            ([16, 1, 15], false, "minecraft:chests/bastion_other", 0x3306),
        ],
        OutpostKind::BoneCatacomb => &[
            ([-2, 10, -2], true, "minecraft:chests/nether_bridge", 0x4401),
            ([2, 10, 2], true, "minecraft:chests/nether_bridge", 0x4402),
            ([-17, 9, -16], true, "minecraft:chests/nether_bridge", 0x4403),
            ([-9, 6, 7], false, "minecraft:chests/bastion_other", 0x4404),
            ([9, 6, -7], false, "minecraft:chests/bastion_other", 0x4405),
            ([-15, 1, 6], false, "minecraft:chests/bastion_other", 0x4406),
        ],
        OutpostKind::ArenaPit => &[
            ([-3, 10, -20], true, "minecraft:chests/bastion_treasure", 0x5501),
            ([3, 10, -20], true, "minecraft:chests/bastion_treasure", 0x5502),
            ([0, 1, 19], true, "minecraft:chests/bastion_treasure", 0x5503),
            ([-19, 1, 0], false, "minecraft:chests/bastion_other", 0x5504),
            ([20, 1, 1], false, "minecraft:chests/bastion_other", 0x5505),
            ([8, 9, 19], false, "minecraft:chests/bastion_hoglin_stable", 0x5506),
        ],
        OutpostKind::AlchemistSpire => &[
            ([-3, 18, -3], true, "minecraft:chests/bastion_treasure", 0x6601),
            ([3, 18, 3], true, "minecraft:chests/bastion_treasure", 0x6602),
            ([0, 18, -5], true, "minecraft:chests/bastion_treasure", 0x6603),
            ([0, 10, -4], true, "minecraft:chests/bastion_treasure", 0x6604),
            ([-19, 1, -19], false, "minecraft:chests/bastion_other", 0x6605),
            ([19, 1, -19], false, "minecraft:chests/bastion_other", 0x6606),
            ([-19, 1, 19], false, "minecraft:chests/bastion_other", 0x6607),
            ([19, 1, 19], false, "minecraft:chests/bastion_other", 0x6608),
        ],
        OutpostKind::HoglinMineshaft => &[
            ([6, 8, -5], true, "minecraft:chests/abandoned_mineshaft", 0x7701),
            ([-15, 1, -16], true, "minecraft:chests/abandoned_mineshaft", 0x7702),
            ([15, 1, -16], true, "minecraft:chests/nether_bridge", 0x7703),
            ([-15, 1, 15], false, "minecraft:chests/abandoned_mineshaft", 0x7704),
            ([15, 1, -6], false, "minecraft:chests/abandoned_mineshaft", 0x7705),
            ([-7, 1, -2], false, "minecraft:chests/bastion_other", 0x7706),
        ],
        OutpostKind::SunkenBurrowVault => &[
            ([12, 1, -5], true, "minecraft:chests/bastion_hoglin_stable", 0x8801),
            ([0, 1, -15], true, "minecraft:chests/bastion_other", 0x8802),
            ([-12, 1, 5], false, "minecraft:chests/bastion_hoglin_stable", 0x8803),
            ([-10, 1, 2], false, "minecraft:chests/bastion_hoglin_stable", 0x8804),
            ([3, 1, 4], false, "minecraft:chests/bastion_other", 0x8805),
            ([9, 1, -7], false, "minecraft:chests/bastion_other", 0x8806),
        ],
        OutpostKind::SubterraneanMagmaCistern => &[
            ([19, 1, -5], true, "minecraft:chests/nether_bridge", 0x9901),
            ([19, 1, 5], true, "minecraft:chests/nether_bridge", 0x9902),
            ([-11, 1, 0], true, "minecraft:chests/bastion_treasure", 0x9903),
            ([0, 1, -12], false, "minecraft:chests/nether_bridge", 0x9904),
            ([0, 1, 12], false, "minecraft:chests/nether_bridge", 0x9905),
            ([14, 1, -6], false, "minecraft:chests/bastion_other", 0x9906),
        ],
        OutpostKind::PlunderCaravan => &[
            ([3, 3, 2], true, "minecraft:chests/bastion_other", 0xAA01),
            ([-18, 3, 1], false, "minecraft:chests/village/village_butcher", 0xAA02),
            ([20, 3, -2], false, "minecraft:chests/village/village_toolsmith", 0xAA03),
            ([-7, 1, -9], true, "minecraft:chests/bastion_other", 0xAA04),
            ([9, 1, 6], false, "minecraft:chests/bastion_other", 0xAA05),
            ([-10, 1, 6], false, "minecraft:chests/bastion_hoglin_stable", 0xAA06),
        ],
        OutpostKind::SteppedNetherZiggurat => &[
            ([-3, 1, -3], true, "minecraft:chests/bastion_treasure", 0xBB01),
            ([3, 1, 3], true, "minecraft:chests/bastion_treasure", 0xBB02),
            ([0, 17, -4], true, "minecraft:chests/bastion_treasure", 0xBB03),
            ([-7, 1, 7], false, "minecraft:chests/nether_bridge", 0xBB04),
            ([7, 1, -7], false, "minecraft:chests/nether_bridge", 0xBB05),
            ([0, 17, 4], false, "minecraft:chests/bastion_other", 0xBB06),
        ],
        OutpostKind::TuskSiegeDam => &[
            ([-13, 1, -13], true, "minecraft:chests/bastion_other", 0xCC01),
            ([-13, 1, 12], true, "minecraft:chests/nether_bridge", 0xCC02),
            ([9, 1, -13], false, "minecraft:chests/bastion_other", 0xCC03),
            ([0, 1, -12], false, "minecraft:chests/bastion_other", 0xCC04),
            ([0, 1, 9], false, "minecraft:chests/bastion_other", 0xCC05),
            ([-14, 1, -1], false, "minecraft:chests/nether_bridge", 0xCC06),
        ],
    }
}

fn place_outpost_details_and_chests(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    cx: i32,
    fy: i32,
    cz: i32,
    kind: OutpostKind,
    roll: u64,
) {
    let base_seed = (roll & 0x7FFF_FFFF) as i64;
    for ([dx, dy, dz], _, table, salt) in outpost_chest_specs(kind) {
        place_chest_with_loot(
            host,
            ow,
            [cx + dx, fy + dy, cz + dz],
            table,
            base_seed ^ (*salt as i64),
        );
    }

    let furn: &[([i32; 3], &str)] = match kind {
        OutpostKind::HoglinVillage => &[
            ([-14, 1, -6], "minecraft:smoker"),
            ([-16, 1, -6], "minecraft:crafting_table"),
            ([-4, 1, -20], "minecraft:barrel"),
            ([12, 1, -3], "minecraft:barrel"),
            ([12, 9, -3], "minecraft:barrel"),
            ([-16, 1, 10], "minecraft:composter"),
            ([18, 1, 14], "minecraft:cauldron"),
        ],
        OutpostKind::InfernalFoundry => &[
            ([-22, 1, -11], "minecraft:blast_furnace"),
            ([-12, 1, -10], "minecraft:blast_furnace"),
            ([12, 1, -10], "minecraft:blast_furnace"),
            ([22, 1, -10], "minecraft:blast_furnace"),
            ([-15, 1, 4], "minecraft:anvil"),
            ([15, 1, 4], "minecraft:smithing_table"),
            ([-12, 1, 4], "minecraft:grindstone"),
            ([-14, 1, -4], "minecraft:lava_cauldron"),
            ([14, 1, 0], "minecraft:lava_cauldron"),
        ],
        OutpostKind::SiegeWatchtower => &[
            ([-11, 1, -14], "minecraft:crafting_table"),
            ([-5, 1, -18], "minecraft:barrel"),
            ([13, 1, 13], "minecraft:anvil"),
            ([16, 1, 18], "minecraft:smithing_table"),
            ([19, 1, 13], "minecraft:grindstone"),
            ([20, 1, 18], "minecraft:target"),
            ([16, 1, -18], "minecraft:cartography_table"),
        ],
        OutpostKind::BoneCatacomb => &[
            ([0, 10, 2], "minecraft:enchanting_table"),
            ([-2, 6, -8], "minecraft:wither_skeleton_skull"),
            ([2, 6, -8], "minecraft:wither_skeleton_skull"),
            ([-8, 6, 8], "minecraft:cauldron"),
            ([8, 6, 8], "minecraft:brewing_stand"),
            ([-17, 1, -19], "minecraft:barrel"),
        ],
        OutpostKind::ArenaPit => &[
            ([-20, 1, 2], "minecraft:anvil"),
            ([19, 1, -2], "minecraft:smithing_table"),
            ([-5, 1, 15], "minecraft:lava_cauldron"),
            ([5, 1, 15], "minecraft:lava_cauldron"),
            ([0, 10, -17], "minecraft:lodestone"),
        ],
        OutpostKind::AlchemistSpire => &[
            ([0, 1, -4], "minecraft:enchanting_table"),
            ([0, 10, 2], "minecraft:respawn_anchor"),
            ([-17, 1, 17], "minecraft:smithing_table"),
            ([17, 1, -17], "minecraft:anvil"),
            ([-17, 1, -17], "minecraft:cauldron"),
            ([17, 1, 17], "minecraft:grindstone"),
        ],
        OutpostKind::HoglinMineshaft => &[
            ([-17, 1, -15], "minecraft:blast_furnace"),
            ([17, 1, -15], "minecraft:smithing_table"),
            ([-17, 1, 13], "minecraft:anvil"),
            ([6, 8, 6], "minecraft:barrel"),
            ([-6, 8, 6], "minecraft:crafting_table"),
        ],
        OutpostKind::SunkenBurrowVault => &[
            ([-15, 1, 6], "minecraft:smoker"),
            ([11, 1, -3], "minecraft:barrel"),
            ([-2, 1, 4], "minecraft:composter"),
            ([2, 1, -14], "minecraft:cauldron"),
        ],
        OutpostKind::SubterraneanMagmaCistern => &[
            ([18, 1, -3], "minecraft:anvil"),
            ([18, 1, 3], "minecraft:smithing_table"),
            ([14, 1, 5], "minecraft:lava_cauldron"),
            ([14, 1, 0], "minecraft:grindstone"),
        ],
        OutpostKind::PlunderCaravan => &[
            ([-6, 1, -7], "minecraft:crafting_table"),
            ([-15, 1, 6], "minecraft:cauldron"),
            ([7, 1, -7], "minecraft:barrel"),
            ([4, 1, 7], "minecraft:anvil"),
        ],
        OutpostKind::SteppedNetherZiggurat => &[
            ([-3, 1, 3], "minecraft:enchanting_table"),
            ([3, 1, -3], "minecraft:respawn_anchor"),
            ([0, 17, 2], "minecraft:lodestone"),
            ([-4, 1, 0], "minecraft:cauldron"),
        ],
        OutpostKind::TuskSiegeDam => &[
            ([-14, 1, -14], "minecraft:anvil"),
            ([-12, 1, -12], "minecraft:smithing_table"),
            ([-14, 1, 10], "minecraft:grindstone"),
            ([-12, 1, 14], "minecraft:crafting_table"),
        ],
    };

    for ([dx, dy, dz], id) in furn {
        place_block_if_loaded(host, ow, [cx + dx, fy + dy, cz + dz], id);
    }
}

fn armor_captain(host: &mut dyn ServerHost, eid: u32, title: &str) {
    let Some(ent) = host.entity(eid) else {
        return;
    };
    let _ = ent.set_custom_name(host, Some(Text::literal(title.to_owned())));
    if let Some(living) = host.living(ent) {
        let _ = living.set_attribute_base(host, "minecraft:max_health", 80.0);
        let _ = living.set_health(host, 80.0);
        for (slot, id) in [
            (EquipmentSlot::Head, "minecraft:netherite_helmet"),
            (EquipmentSlot::Chest, "minecraft:golden_chestplate"),
            (EquipmentSlot::MainHand, "minecraft:netherite_axe"),
        ] {
            if let Ok(ident) = Identifier::parse(id)
                && let Some(key) = host.item_key(&ident)
                && let Some(stack) = ItemStack::new(key, 1)
            {
                let _ = living.set_equipment(host, slot, Some(stack));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct GarrisonAnchor {
    primary: &'static str,
    variant_a: &'static str,
    variant_b: &'static str,
    pos: [i32; 3],
    title: Option<&'static str>,
}

const fn ga(
    primary: &'static str,
    variant_a: &'static str,
    variant_b: &'static str,
    pos: [i32; 3],
    title: Option<&'static str>,
) -> GarrisonAnchor {
    GarrisonAnchor {
        primary,
        variant_a,
        variant_b,
        pos,
        title,
    }
}

fn garrison_pool(kind: OutpostKind) -> &'static [GarrisonAnchor] {
    match kind {
        OutpostKind::HoglinVillage => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:piglin", [-8, 9, -18], Some("Stable-Bastion Overseer")),
                ga("minecraft:piglin_brute", "minecraft:piglin", "minecraft:piglin", [14, 9, -10], Some("Loft Swine-Warden")),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [-14, 1, 10], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:hoglin", [-8, 1, 12], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:hoglin", [-12, 1, 18], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [14, 1, 14], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [-8, 1, -15], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [0, 1, -15], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:piglin", [14, 1, -8], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [1, 1, 16], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:piglin", [8, 9, -10], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-12, 9, -8], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [-2, 9, -10], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [16, 1, 2], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-2, 1, 6], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:piglin", [-5, 1, -18], None),
            ];
            POOL
        }
        OutpostKind::InfernalFoundry => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-15, 1, 16], Some("Slag-Bastion Master")),
                ga("minecraft:piglin_brute", "minecraft:blaze", "minecraft:piglin_brute", [-2, 11, -2], Some("Bridge Smelter-Warden")),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [-14, 11, -3], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:piglin", [14, 11, -3], None),
                ga("minecraft:blaze", "minecraft:magma_cube", "minecraft:blaze", [-16, 11, 4], None),
                ga("minecraft:blaze", "minecraft:magma_cube", "minecraft:blaze", [15, 11, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-12, 1, -16], None),
                ga("minecraft:wither_skeleton", "minecraft:wither_skeleton", "minecraft:blaze", [14, 1, -14], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [-14, 1, -1], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [14, 1, -1], None),
                ga("minecraft:magma_cube", "minecraft:magma_cube", "minecraft:blaze", [0, 1, -1], None),
                ga("minecraft:magma_cube", "minecraft:blaze", "minecraft:magma_cube", [0, 1, -18], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-12, 1, 18], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [14, 1, 10], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:magma_cube", [-19, 1, 5], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:blaze", [20, 1, 12], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-22, 1, -20], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [22, 1, -14], None),
                ga("minecraft:magma_cube", "minecraft:piglin", "minecraft:hoglin", [16, 1, 18], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:piglin", [-15, 1, 8], None),
            ];
            POOL
        }
        OutpostKind::SiegeWatchtower => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:piglin", [15, 16, -16], Some("Keep Watch-Captain")),
                ga("minecraft:piglin_brute", "minecraft:piglin", "minecraft:piglin_brute", [-15, 9, -8], Some("Housing Bastion Reeve")),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-13, 9, -4], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [0, 9, 4], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-15, 1, -14], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [-13, 1, -8], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:piglin_brute", [-5, 1, -12], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-3, 1, -6], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [15, 9, -10], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [15, 23, -10], None),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [14, 1, -12], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [15, 1, 14], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [-12, 1, 14], None),
                ga("minecraft:hoglin", "minecraft:piglin", "minecraft:hoglin", [8, 1, 16], None),
                ga("minecraft:piglin", "minecraft:blaze", "minecraft:piglin", [12, 23, -18], None),
                ga("minecraft:piglin", "minecraft:blaze", "minecraft:piglin", [20, 23, -8], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [-2, 1, 16], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-6, 1, 16], None),
            ];
            POOL
        }
        OutpostKind::BoneCatacomb => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [0, 10, -3], Some("Ossuary Reliquary-Lord")),
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-15, 1, -15], Some("Cairn Keep-Captain")),
                ga("minecraft:wither_skeleton", "minecraft:wither_skeleton", "minecraft:blaze", [-3, 10, 2], None),
                ga("minecraft:wither_skeleton", "minecraft:wither_skeleton", "minecraft:piglin", [3, 10, -2], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [-7, 6, 3], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [7, 6, -3], None),
                ga("minecraft:wither_skeleton", "minecraft:wither_skeleton", "minecraft:magma_cube", [0, 1, 3], None),
                ga("minecraft:wither_skeleton", "minecraft:zoglin", "minecraft:wither_skeleton", [-3, 1, -3], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [-8, 6, -8], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [8, 6, 8], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-18, 1, 0], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [18, 1, 0], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [0, 1, 19], None),
                ga("minecraft:magma_cube", "minecraft:wither_skeleton", "minecraft:magma_cube", [-15, 1, -11], None),
                ga("minecraft:magma_cube", "minecraft:wither_skeleton", "minecraft:magma_cube", [15, 1, 11], None),
                ga("minecraft:piglin", "minecraft:zoglin", "minecraft:piglin", [15, 1, -11], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [-16, 9, -15], None),
            ];
            POOL
        }
        OutpostKind::ArenaPit => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [0, 10, -17], Some("Pit Warlord")),
                ga("minecraft:piglin_brute", "minecraft:piglin", "minecraft:piglin_brute", [0, 1, 17], Some("Beastmaster Warden")),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [-6, 1, 0], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [6, 1, 0], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:magma_cube", [0, 1, -6], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [0, 1, 6], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-3, 1, -3], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [3, 1, 3], None),
                ga("minecraft:wither_skeleton", "minecraft:hoglin", "minecraft:blaze", [-11, 1, 0], None),
                ga("minecraft:wither_skeleton", "minecraft:hoglin", "minecraft:blaze", [11, 1, 0], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-19, 1, 2], None),
                ga("minecraft:piglin", "minecraft:zoglin", "minecraft:piglin", [24, 1, 0], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [-12, 4, -10], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [12, 4, 10], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-4, 10, -19], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [4, 10, -19], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-7, 7, 17], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [7, 7, 17], None),
                ga("minecraft:magma_cube", "minecraft:hoglin", "minecraft:magma_cube", [-4, 1, 4], None),
                ga("minecraft:magma_cube", "minecraft:zoglin", "minecraft:magma_cube", [4, 1, -4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:hoglin", [0, 1, -11], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:hoglin", [0, 1, 11], None),
            ];
            POOL
        }
        OutpostKind::AlchemistSpire => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:piglin_brute", [0, 18, 3], Some("High Vault Commander")),
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [0, 10, -2], Some("Bullion Shield-Captain")),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [0, 1, -5], Some("Counting Gate-Reeve")),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-4, 18, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [4, 18, -4], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [-5, 10, -2], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:piglin", [5, 10, 2], None),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [-4, 1, 4], None),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin", [4, 1, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [-5, 1, -4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [5, 1, -4], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [12, 11, 12], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [-16, 10, -16], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [0, 1, -16], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [0, 1, 16], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-16, 1, 0], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [16, 1, 0], None),
                ga("minecraft:piglin", "minecraft:zoglin", "minecraft:piglin", [-18, 1, -16], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [18, 1, -16], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-18, 1, 16], None),
                ga("minecraft:piglin", "minecraft:magma_cube", "minecraft:piglin", [18, 1, 16], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [0, 10, 5], None),
                ga("minecraft:piglin", "minecraft:blaze", "minecraft:piglin", [-5, 18, -5], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [5, 18, 5], None),
            ];
            POOL
        }
        OutpostKind::HoglinMineshaft => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [6, 8, -5], Some("Deep-Shift Foreman")),
                ga("minecraft:piglin_brute", "minecraft:hoglin", "minecraft:piglin_brute", [-15, 1, -10], Some("Tusk-Miner Boss")),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [15, 1, -10], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [-15, 1, 10], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [-15, 1, -6], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [6, 1, 2], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-5, 1, 6], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:magma_cube", [-15, 1, 1], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [15, 1, -1], None),
                ga("minecraft:magma_cube", "minecraft:magma_cube", "minecraft:piglin", [1, 1, -15], None),
                ga("minecraft:magma_cube", "minecraft:wither_skeleton", "minecraft:magma_cube", [-1, 1, 15], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [6, 8, 6], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [-6, 8, -6], None),
                ga("minecraft:piglin", "minecraft:zoglin", "minecraft:piglin", [3, 1, -3], None),
                ga("minecraft:hoglin", "minecraft:piglin", "minecraft:hoglin", [-20, 1, 1], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [20, 1, -1], None),
            ];
            POOL
        }
        OutpostKind::SunkenBurrowVault => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:hoglin", [11, 1, -5], Some("Deep Burrow Sow-Guard")),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [-4, 1, -2], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [4, 1, 2], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:hoglin", [-11, 1, 5], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [12, 1, -3], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [0, 1, -12], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [2, 1, 5], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-2, 1, -6], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [-9, 1, 4], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [9, 1, -5], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-1, 1, -16], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [5, 1, 2], None),
                ga("minecraft:zoglin", "minecraft:hoglin", "minecraft:piglin", [-5, 1, -2], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-13, 1, 3], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:hoglin", [0, 1, 6], None),
                ga("minecraft:hoglin", "minecraft:piglin", "minecraft:hoglin", [3, 1, -4], None),
            ];
            POOL
        }
        OutpostKind::SubterraneanMagmaCistern => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [16, 1, 2], Some("Siphon Chief Engineer")),
                ga("minecraft:piglin_brute", "minecraft:blaze", "minecraft:piglin_brute", [-13, 1, 0], Some("Magma Valve Warden")),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [0, 1, -6], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [0, 1, 6], None),
                ga("minecraft:blaze", "minecraft:magma_cube", "minecraft:blaze", [-6, 1, 0], None),
                ga("minecraft:blaze", "minecraft:magma_cube", "minecraft:blaze", [6, 1, 0], None),
                ga("minecraft:magma_cube", "minecraft:magma_cube", "minecraft:blaze", [14, 1, -4], None),
                ga("minecraft:magma_cube", "minecraft:wither_skeleton", "minecraft:magma_cube", [14, 1, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [18, 1, 0], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [19, 1, -3], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [19, 1, 3], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [0, 1, -13], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [0, 1, 13], None),
                ga("minecraft:piglin", "minecraft:blaze", "minecraft:piglin", [-13, 1, -1], None),
                ga("minecraft:magma_cube", "minecraft:piglin", "minecraft:blaze", [11, 1, 0], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:blaze", [-3, 1, 1], None),
            ];
            POOL
        }
        OutpostKind::PlunderCaravan => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:piglin", [-7, 8, -8], Some("Toll-Bastion Outrider")),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [-25, 1, 1], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:hoglin", [-4, 1, 2], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [13, 1, -2], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:piglin_brute", [-19, 1, 6], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [-18, 1, -6], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [2, 1, -6], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:piglin", [19, 1, 5], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [18, 1, -7], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:hoglin", [-7, 1, -8], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [7, 1, -5], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:hoglin", [25, 1, 0], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-14, 1, 7], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:zoglin", [5, 1, 6], None),
                ga("minecraft:hoglin", "minecraft:piglin", "minecraft:hoglin", [-5, 1, -1], None),
                ga("minecraft:piglin", "minecraft:piglin", "minecraft:wither_skeleton", [12, 1, 6], None),
            ];
            POOL
        }
        OutpostKind::SteppedNetherZiggurat => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:wither_skeleton", [0, 17, -2], Some("Ziggurat High Priest")),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [0, 1, 4], Some("Crypt Tusk-Reeve")),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-4, 17, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [4, 17, -4], None),
                ga("minecraft:blaze", "minecraft:blaze", "minecraft:wither_skeleton", [-4, 17, -4], None),
                ga("minecraft:blaze", "minecraft:wither_skeleton", "minecraft:blaze", [4, 17, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [-7, 1, -7], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin_brute", "minecraft:wither_skeleton", [7, 1, 7], None),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin", [-7, 1, 0], None),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin", [7, 1, 0], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-19, 1, 0], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [19, 1, 0], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [0, 4, -22], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [0, 4, 22], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:piglin", [0, 1, -7], None),
                ga("minecraft:magma_cube", "minecraft:wither_skeleton", "minecraft:piglin", [-2, 1, 7], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [2, 17, 0], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-2, 17, 0], None),
            ];
            POOL
        }
        OutpostKind::TuskSiegeDam => {
            const POOL: &[GarrisonAnchor] = &[
                ga("minecraft:piglin_brute", "minecraft:piglin_brute", "minecraft:piglin", [-13, 1, -13], Some("Siege Master Wright")),
                ga("minecraft:piglin_brute", "minecraft:wither_skeleton", "minecraft:piglin_brute", [10, 1, 2], Some("Ram-Squad Foreman")),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [-13, 1, 11], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [-4, 1, -13], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-4, 1, 11], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:zoglin", [9, 1, -2], None),
                ga("minecraft:hoglin", "minecraft:zoglin", "minecraft:hoglin", [11, 1, 2], None),
                ga("minecraft:hoglin", "minecraft:hoglin", "minecraft:piglin", [-15, 1, 0], None),
                ga("minecraft:wither_skeleton", "minecraft:blaze", "minecraft:wither_skeleton", [-13, 1, 4], None),
                ga("minecraft:wither_skeleton", "minecraft:piglin", "minecraft:wither_skeleton", [3, 1, -13], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [-15, 1, -6], None),
                ga("minecraft:blaze", "minecraft:piglin", "minecraft:blaze", [0, 1, -17], None),
                ga("minecraft:piglin", "minecraft:hoglin", "minecraft:piglin", [-2, 1, 15], None),
                ga("minecraft:piglin", "minecraft:piglin_brute", "minecraft:piglin", [17, 1, -8], None),
                ga("minecraft:magma_cube", "minecraft:piglin", "minecraft:hoglin", [-6, 1, -17], None),
                ga("minecraft:piglin", "minecraft:wither_skeleton", "minecraft:piglin", [0, 1, 2], None),
            ];
            POOL
        }
    }
}

pub(crate) fn compute_outpost_garrison_specs(
    kind: OutpostKind,
    roll: u64,
) -> Vec<(&'static str, [i32; 3], Option<&'static str>)> {
    let pool = garrison_pool(kind);
    let (min_cnt, max_cnt): (usize, usize) = match kind {
        OutpostKind::HoglinVillage | OutpostKind::PlunderCaravan => (6, 12),
        OutpostKind::SunkenBurrowVault => (8, 14),
        OutpostKind::SiegeWatchtower | OutpostKind::BoneCatacomb | OutpostKind::HoglinMineshaft => {
            (9, 16)
        }
        OutpostKind::InfernalFoundry
        | OutpostKind::TuskSiegeDam
        | OutpostKind::SubterraneanMagmaCistern => (11, 18),
        OutpostKind::ArenaPit | OutpostKind::SteppedNetherZiggurat => (13, 21),
        OutpostKind::AlchemistSpire => (15, 24),
    };
    let max_clamped = max_cnt.min(pool.len());
    let span = (max_clamped - min_cnt + 1).max(1) as u64;
    let target = min_cnt + ((spatial_hash(kind.to_u8() as i32, 77, 13, roll) % span) as usize);
    let squad_style = (roll >> 4) % 4;

    let mut ranked: Vec<(u64, &GarrisonAnchor)> = pool
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let leader_bonus = if a.title.is_some() { 0 } else { 1u64 << 62 };
            let key = leader_bonus
                | (spatial_hash(a.pos[0], a.pos[1] + i as i32, a.pos[2], roll ^ 0x4E11_A931)
                    & ((1u64 << 62) - 1));
            (key, a)
        })
        .collect();
    ranked.sort_by_key(|(k, _)| *k);

    ranked
        .into_iter()
        .take(target)
        .map(|(k, a)| {
            let mob = match squad_style {
                1 => a.variant_a,
                2 => a.variant_b,
                3 => match (k >> 3) % 3 {
                    0 => a.primary,
                    1 => a.variant_a,
                    _ => a.variant_b,
                },
                _ => a.primary,
            };
            let title = if a.title.is_some() && mob == "minecraft:piglin_brute" {
                a.title
            } else {
                None
            };
            (mob, a.pos, title)
        })
        .collect()
}

fn spawn_outpost_garrison(
    host: &mut dyn ServerHost,
    state: &mut RiftState,
    cx: i32,
    fy: i32,
    cz: i32,
    kind: OutpostKind,
    roll: u64,
) {
    for (mob_kind, [dx, dy, dz], captain_title) in compute_outpost_garrison_specs(kind, roll) {
        let mut nbt = Compound::new();
        nbt.insert("PersistenceRequired".into(), Tag::Byte(1));
        if is_piglin_or_hoglin(mob_kind) {
            nbt.insert("IsImmuneToZombification".into(), Tag::Byte(1));
            nbt.insert("TimeInOverworld".into(), Tag::Int(0));
            if strip_ns(mob_kind) == "hoglin" {
                nbt.insert("CannotBeHunted".into(), Tag::Byte(1));
            }
        }
        let pos = [
            f64::from(cx + dx) + 0.5,
            f64::from(fy + dy),
            f64::from(cz + dz) + 0.5,
        ];
        if let Some(eid) = host.summon(OVERWORLD, mob_kind, pos, nbt) {
            state.known_nether_mobs.insert(eid);
            if let Some(ent) = host.entity(eid) {
                let _ = ent.add_tag(host, "rift_bleed:nether_ally");
            }
            if let Some(title) = captain_title {
                armor_captain(host, eid, title);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::build_ring_columns;
    use std::collections::{HashMap, HashSet, VecDeque};

    fn matured_rift() -> RiftSource {
        RiftSource {
            id: 1,
            center: [0, 64, 0],
            active_portal: true,
            contained: false,
            flavor: NetherFlavor::CrimsonForest,
            age_ticks: 20_000,
            corrupted_blocks: 260_000,
            max_radius_sq: 120 * 120,
            ring_radius: 120,
            ring_columns: build_ring_columns(0, 0, 120),
            active_column: None,
            deepen_radius: 26,
            deepen_columns: Vec::new(),
            max_deepen_reached: 26,
            bastions_placed: 0,
            outposts_placed: 0,
            citadel_spawned: false,
            boss_uuid: None,
            pacified: false,
            regressing: false,
            regress_radius: 0,
            regress_columns: Vec::new(),
            regress_active_column: None,
        }
    }

    #[test]
    fn outposts_are_balanced_widely_spaced_and_quiet_unless_high_value() {
        let mut rift = matured_rift();

        // Low/early corruption below 165k blocks or radius < 155 never spawns structures prematurely.
        let too_small = ConnectedWasteland {
            total_corrupted_blocks: 130_000,
            total_area_radius_sq: 130 * 130,
            max_deepen_radius: 20,
            max_ring_radius: 130,
            total_bastions_placed: 0,
            total_outposts_placed: 0,
            member_count: 1,
        };
        assert_eq!(wasteland_eligible_for_outpost(&rift, too_small), None);

        // Frontier sites unlock around 165k & radius 155 without high-value or industrial megastructures.
        let early = ConnectedWasteland {
            total_corrupted_blocks: 175_000,
            total_area_radius_sq: 160 * 160,
            max_deepen_radius: 22,
            max_ring_radius: 160,
            total_bastions_placed: 0,
            total_outposts_placed: 0,
            member_count: 1,
        };
        for rid in 0..8u64 {
            let mut r = rift.clone();
            r.id = rid;
            let k = wasteland_eligible_for_outpost(&r, early).expect("should unlock frontier");
            assert!(!k.is_high_value(), "{k:?} should not appear on frontier #1");
            assert!(
                !matches!(
                    k,
                    OutpostKind::InfernalFoundry | OutpostKind::SubterraneanMagmaCistern
                ),
                "{k:?} should not appear on frontier #1"
            );
        }

        // Second structure requires significantly wider expansion (>= 430k blocks AND ring >= 210).
        let mid_blocked = ConnectedWasteland {
            total_corrupted_blocks: 300_000,
            total_area_radius_sq: 180 * 180,
            max_deepen_radius: 24,
            max_ring_radius: 180,
            total_bastions_placed: 1,
            total_outposts_placed: 1,
            member_count: 1,
        };
        assert_eq!(wasteland_eligible_for_outpost(&rift, mid_blocked), None);

        // Mature huge wastelands can still roll ALL 12 archetypes (including the very rare Treasury),
        // strictly ordered so common loot structures appear much more often than top-treasure vaults.
        let mut counts = std::collections::HashMap::<OutpostKind, usize>::new();
        for rid in 0..50u64 {
            for placed in 2..22u32 {
                rift.id = rid + 1;
                rift.center = [(rid as i32) * 512, 64, (placed as i32) * 320];
                rift.outposts_placed = placed;
                let w = ConnectedWasteland {
                    total_corrupted_blocks: 25_000_000,
                    total_area_radius_sq: 2000 * 2000,
                    max_deepen_radius: 40,
                    max_ring_radius: 2000,
                    total_bastions_placed: 4,
                    total_outposts_placed: placed,
                    member_count: 1,
                };
                let kind =
                    wasteland_eligible_for_outpost(&rift, w).expect("should unlock mature outpost");
                *counts.entry(kind).or_insert(0) += 1;
            }
        }
        for kind in OutpostKind::ALL {
            assert!(
                counts.get(&kind).copied().unwrap_or(0) >= 1,
                "missing {kind:?} across 1000 mature rolls — should be rare, not impossible"
            );
        }
        let farm_cnt = counts[&OutpostKind::HoglinVillage];
        let caravan_cnt = counts[&OutpostKind::PlunderCaravan];
        let forge_cnt = counts[&OutpostKind::InfernalFoundry];
        let treasury_cnt = counts[&OutpostKind::AlchemistSpire];
        assert!(
            farm_cnt > forge_cnt * 2 && caravan_cnt > forge_cnt * 2,
            "common farm/caravan should spawn much more often than forge (farm={farm_cnt}, caravan={caravan_cnt}, forge={forge_cnt})"
        );
        assert!(
            treasury_cnt < forge_cnt && treasury_cnt * 5 < farm_cnt,
            "War-Treasury must be very rare relative to forge/farm (treasury={treasury_cnt}, forge={forge_cnt}, farm={farm_cnt})"
        );

        // Chat spam check: only high-value structures broadcast; common & underground stay quiet!
        assert!(OutpostKind::AlchemistSpire.is_high_value());
        assert!(OutpostKind::SteppedNetherZiggurat.is_high_value());
        assert!(!OutpostKind::HoglinVillage.is_high_value());
        assert!(!OutpostKind::HoglinMineshaft.is_high_value());
        assert!(!OutpostKind::PlunderCaravan.is_high_value());
        assert!(OutpostKind::HoglinMineshaft.is_underground());
        assert!(OutpostKind::SunkenBurrowVault.is_underground());
        assert!(OutpostKind::SubterraneanMagmaCistern.is_underground());
        assert!(!OutpostKind::PlunderCaravan.is_underground());

        // Wide spacing & player spawn distance checks.
        let mut st = RiftState::new();
        rift.center = [0, 64, 0];
        st.rifts.push(rift);
        assert!(!site_clear_for_outpost(&st, 110, 20)); // < MIN_OUTPOST_PORTAL_DIST (120)
        assert!(site_clear_for_outpost(&st, 130, 20));
        st.outposts.push(OutpostSite {
            center: [130, 64, 20],
            kind: OutpostKind::HoglinVillage,
            flavor: NetherFlavor::CrimsonForest,
        });
        assert!(!site_clear_for_outpost(&st, 320, 20)); // 190 < MIN_OUTPOST_SPACING (250)
        assert!(site_clear_for_outpost(&st, 400, 20)); // 270 >= 250
        // High-value strongholds require extra breathing room from each other (>= 340).
        st.outposts.push(OutpostSite {
            center: [500, 64, 20],
            kind: OutpostKind::AlchemistSpire,
            flavor: NetherFlavor::CrimsonForest,
        });
        assert!(!site_clear_for_outpost_kind(
            &st,
            800,
            20,
            OutpostKind::SteppedNetherZiggurat
        ));
        assert!(site_clear_for_outpost_kind(
            &st,
            850,
            20,
            OutpostKind::SteppedNetherZiggurat
        ));
        // Underground Mineshaft keeps >= 120 blocks from surface centers.
        assert!(!site_clear_for_outpost_kind(
            &st,
            200,
            20,
            OutpostKind::HoglinMineshaft
        ));
        assert!(site_clear_for_outpost_kind(
            &st,
            260,
            20,
            OutpostKind::HoglinMineshaft
        ));
        // Players must be far away (>= 120 blocks) so structures do not pop in nearby.
        assert!(!all_players_far_from(
            &[[100, 64, 100]],
            [180, 64, 100],
            MIN_PLAYER_DIST_FOR_OUTPOST
        ));
        assert!(all_players_far_from(
            &[[100, 64, 100]],
            [240, 64, 100],
            MIN_PLAYER_DIST_FOR_OUTPOST
        ));
    }

    #[test]
    fn garrison_count_and_composition_vary_across_rolls() {
        for kind in OutpostKind::ALL {
            let mut counts = HashSet::new();
            let mut mixes = HashSet::new();
            for seed in 0..32u64 {
                let roll = spatial_hash(seed as i32, 19, 41, seed ^ 0xBADC_0FFE);
                let g = compute_outpost_garrison_specs(kind, roll);
                counts.insert(g.len());
                let mut distinct_mobs: Vec<&'static str> = g.iter().map(|(m, _, _)| *m).collect();
                distinct_mobs.sort_unstable();
                distinct_mobs.dedup();
                mixes.insert(distinct_mobs);
            }
            assert!(
                counts.len() >= 3,
                "{kind:?} garrison headcount should vary across seeds, got {counts:?}"
            );
            assert!(
                mixes.len() >= 2,
                "{kind:?} enemy composition should vary across seeds, got {mixes:?}"
            );
        }

        let avg = |k: OutpostKind| -> usize {
            (0..16u64)
                .map(|s| compute_outpost_garrison_specs(k, s * 131 + 7).len())
                .sum::<usize>()
        };
        assert!(avg(OutpostKind::AlchemistSpire) > avg(OutpostKind::HoglinVillage));
    }

    #[test]
    fn all_twelve_outpost_blueprints_are_grounded_roofed_and_clearance_verified() {
        for kind in OutpostKind::ALL {
            let half = outpost_half_extent(kind);
            assert!(
                half >= 22,
                "{kind:?} half extent should be large (>= 22), got {half}"
            );

            for roll in [0u64, 0xDEAD_BEEF_1234_5678] {
                let mut grid: HashMap<[i32; 3], OMat> = HashMap::new();
                for dx in -half..=half {
                    for dz in -half..=half {
                        let col_roll = spatial_hash(dx, 64, dz, roll);
                        let (floor_mat, upper) = plan_outpost_column(kind, dx, dz, col_roll);
                        if floor_mat == OMat::Air {
                            assert!(
                                upper.is_empty(),
                                "{kind:?} has upper blocks above Air floor at [{dx}, {dz}]"
                            );
                            continue;
                        }
                        grid.insert([dx, 0, dz], floor_mat);
                        for (dy, mat) in upper {
                            assert_ne!(mat, OMat::Air, "unexpected Air in upper list");
                            grid.insert([dx, dy, dz], mat);
                        }
                    }
                }

                // 1. 6-connected BFS support check from dy = 0 guarantees ZERO floating blocks!
                let mut visited: HashSet<[i32; 3]> = HashSet::new();
                let mut q: VecDeque<[i32; 3]> = VecDeque::new();
                for pos in grid.keys() {
                    if pos[1] == 0 {
                        visited.insert(*pos);
                        q.push_back(*pos);
                    }
                }
                while let Some([x, y, z]) = q.pop_front() {
                    for [nx, ny, nz] in [
                        [x + 1, y, z],
                        [x - 1, y, z],
                        [x, y + 1, z],
                        [x, y - 1, z],
                        [x, y, z + 1],
                        [x, y, z - 1],
                    ] {
                        let np = [nx, ny, nz];
                        if grid.contains_key(&np) && visited.insert(np) {
                            q.push_back(np);
                        }
                    }
                }
                for (pos, mat) in &grid {
                    assert!(
                        visited.contains(pos),
                        "{kind:?} (roll={roll:#x}) has floating block {mat:?} at {pos:?}"
                    );
                }

                // 2. Supported props (campfires/lanterns/rails/torches/carpets/anvils/tnt) and chains must attach solidly.
                for (&[x, y, z], &mat) in &grid {
                    if matches!(
                        mat,
                        OMat::Campfire
                            | OMat::SoulCampfire
                            | OMat::SoulFire
                            | OMat::SoulLantern
                            | OMat::Lantern
                            | OMat::Glowstone
                            | OMat::RedCarpet
                            | OMat::Anvil
                            | OMat::Rail
                            | OMat::Torch
                            | OMat::SoulTorch
                    ) {
                        assert!(
                            grid.get(&[x, y - 1, z]).is_some_and(|below| !matches!(
                                below,
                                OMat::Lava | OMat::Campfire | OMat::SoulFire | OMat::Rail
                            )),
                            "{kind:?} has unsupported {mat:?} at [{x}, {y}, {z}]"
                        );
                    }
                    if mat == OMat::Chain {
                        assert!(
                            grid.contains_key(&[x, y + 1, z]),
                            "{kind:?} has unattached Chain at [{x}, {y}, {z}]"
                        );
                    }
                }

                // 3. Every chest sits on solid support with Air at its position + 1 block above.
                let chests = outpost_chest_specs(kind);
                assert!(chests.len() >= 6, "{kind:?} should have >= 6 chests");
                for ([dx, dy, dz], _, _, _) in chests {
                    let below = grid.get(&[*dx, dy - 1, *dz]);
                    assert!(
                        below.is_some_and(|b| !matches!(b, OMat::Lava | OMat::Campfire | OMat::SoulFire | OMat::Rail)),
                        "{kind:?} chest at [{dx}, {dy}, {dz}] lacks solid floor below"
                    );
                    assert!(
                        !grid.contains_key(&[*dx, *dy, *dz])
                            && !grid.contains_key(&[*dx, dy + 1, *dz]),
                        "{kind:?} chest at [{dx}, {dy}, {dz}] blocked by geometry"
                    );
                }

                // 4. Every possible garrison spawn anchor must stand on solid ground with 2 blocks headroom.
                let pool = garrison_pool(kind);
                assert!(pool.len() >= 16, "{kind:?} should field >= 16 anchors");
                for a in pool {
                    let [dx, dy, dz] = a.pos;
                    let below = grid.get(&[dx, dy - 1, dz]);
                    assert!(
                        below.is_some_and(|b| !matches!(b, OMat::Lava | OMat::Campfire | OMat::SoulFire)),
                        "{kind:?} mob {} at [{dx}, {dy}, {dz}] lacks solid floor below",
                        a.primary
                    );
                    assert!(
                        !grid.contains_key(&[dx, dy, dz])
                            && !grid.contains_key(&[dx, dy + 1, dz]),
                        "{kind:?} mob {} at [{dx}, {dy}, {dz}] suffocated in block",
                        a.primary
                    );
                }
            }
        }
    }
}
