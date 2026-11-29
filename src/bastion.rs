use crate::corruption::{is_nether_terrain_block, is_open_space, is_water_like};
use crate::mobs::paint_biome_column;
use crate::state::{ConnectedWasteland, PendingBastion, RiftState};
use crate::types::{
    BastionSite, NetherFlavor, OVERWORLD, OVERWORLD_MAX_Y, OVERWORLD_MIN_Y, RiftSource, dist_sq,
    horiz_dist_sq, spatial_hash, strip_ns,
};
use mod_api::{
    BlockEdit, BlockRun, BlockState, BlockUpdateFlags, Compound, Heightmap, LevelRef, ServerHost,
    Text,
};

const BASTION_CHECK_INTERVAL_TICKS: u64 = 120;
const BASTION_OFFSET_TICK: u64 = 40;
const MIN_RIFT_BLOCKS_FOR_BASTION: u64 = 145_000;
const MIN_RADIUS_SQ_FOR_BASTION: i64 = 96 * 96;
const MIN_DEEPEN_RADIUS_FOR_BASTION: i32 = 22;
const SECOND_BASTION_BLOCKS: u64 = 340_000;
const SECOND_BASTION_RING_RADIUS: i32 = 112;
const THIRD_BASTION_BLOCKS: u64 = 600_000;
const THIRD_BASTION_RING_RADIUS: i32 = 134;
const EXTRA_BASTION_BLOCKS_STEP: u64 = 240_000;
const MIN_BASTION_SPACING: i64 = 170;
/// Keeps Bastions strictly on the corrupted outskirts so the portal epicenter
/// stays clear for the unique central Citadel.
pub const MIN_BASTION_PORTAL_DIST: i64 = 92;
const MIN_PLAYER_DIST_FOR_BASTION: i64 = 96;

/// Follows `#minecraft:has_structure/bastion_remnant`: Bastion Remnants form in
/// Crimson Forest, Warped Forest, Soul Sand Valley, and Nether Wastes — never Basalt Deltas.
pub fn is_valid_bastion_biome(flavor: NetherFlavor) -> bool {
    !matches!(flavor, NetherFlavor::BasaltDeltas)
}

pub fn select_dominant_bastion_biome(
    counts: &[usize; 5],
    total_samples: usize,
) -> Option<NetherFlavor> {
    if total_samples == 0 || counts[NetherFlavor::BasaltDeltas.to_u8() as usize] > 0 {
        return None;
    }
    let mut best: Option<(NetherFlavor, usize)> = None;
    for flavor in [
        NetherFlavor::CrimsonForest,
        NetherFlavor::WarpedForest,
        NetherFlavor::SoulSandValley,
        NetherFlavor::NetherWastes,
    ] {
        let count = counts[flavor.to_u8() as usize];
        if best.is_none_or(|(_, bc)| count > bc) {
            best = Some((flavor, count));
        }
    }
    let (dominant, dom_count) = best?;
    if dom_count * 25 >= total_samples * 20 {
        Some(dominant)
    } else {
        None
    }
}

/// Releases any active or post-placement Bastion forced chunks cleanly.
pub fn release_bastion_chunks(host: &mut dyn ServerHost, level: LevelRef, state: &mut RiftState) {
    if let Some(pending) = state.pending_bastion.take() {
        for c in pending.forced_chunks {
            if let Some(chunk_ref) = level.chunk_ref(host, c) {
                let _ = chunk_ref.set_forced(host, false);
            }
        }
    }
    for c in state.bastion_release_chunks.drain(..) {
        if let Some(chunk_ref) = level.chunk_ref(host, c) {
            let _ = chunk_ref.set_forced(host, false);
        }
    }
    state.bastion_release_ttl = 0;
}

pub fn tick_bastion_emergence(host: &mut dyn ServerHost, level: LevelRef, state: &mut RiftState) {
    if state.bastion_release_ttl > 0 {
        state.bastion_release_ttl -= 1;
        if state.bastion_release_ttl == 0 {
            for c in state.bastion_release_chunks.drain(..) {
                if let Some(chunk_ref) = level.chunk_ref(host, c) {
                    let _ = chunk_ref.set_forced(host, false);
                }
            }
        }
    }

    if state.pending_bastion.is_some() {
        process_pending_bastion(host, level, state);
        return;
    }

    if state.paused || state.tick % BASTION_CHECK_INTERVAL_TICKS != BASTION_OFFSET_TICK {
        return;
    }
    if state.rifts.is_empty() {
        return;
    }

    let player_positions = overworld_player_positions(host);
    let len = state.rifts.len();
    let start = ((state.tick / BASTION_CHECK_INTERVAL_TICKS) as usize) % len;

    for off in 0..len {
        let idx = (start + off) % len;
        let wasteland = state.connected_wasteland_for(idx);
        let rift = &state.rifts[idx];
        if !wasteland_eligible_for_bastion(rift, wasteland) {
            continue;
        }
        if let Some((origin, flavor, cand_roll)) =
            find_bastion_site(host, level, state, rift, wasteland.total_area_radius_sq, &player_positions)
        {
            stage_pending_bastion(host, level, state, rift.id, origin, flavor, cand_roll);
            break;
        }
    }
}

pub fn wasteland_eligible_for_bastion(rift: &RiftSource, wasteland: ConnectedWasteland) -> bool {
    if rift.contained || rift.pacified || rift.regressing {
        return false;
    }
    if wasteland.total_corrupted_blocks < MIN_RIFT_BLOCKS_FOR_BASTION
        || wasteland.total_area_radius_sq < MIN_RADIUS_SQ_FOR_BASTION
        || wasteland.max_deepen_radius < MIN_DEEPEN_RADIUS_FOR_BASTION
    {
        return false;
    }
    match wasteland.total_bastions_placed {
        0 => true,
        1 => {
            wasteland.total_corrupted_blocks >= SECOND_BASTION_BLOCKS
                && wasteland.max_ring_radius >= SECOND_BASTION_RING_RADIUS
        }
        2 => {
            wasteland.total_corrupted_blocks >= THIRD_BASTION_BLOCKS
                && wasteland.max_ring_radius >= THIRD_BASTION_RING_RADIUS
        }
        n => {
            let extra = (n - 2) as u64;
            let req_blocks = THIRD_BASTION_BLOCKS + extra * EXTRA_BASTION_BLOCKS_STEP;
            let req_ring = THIRD_BASTION_RING_RADIUS + (((extra as f64).sqrt() * 14.0) as i32);
            wasteland.total_corrupted_blocks >= req_blocks && wasteland.max_ring_radius >= req_ring
        }
    }
}

#[cfg(test)]
pub fn rift_eligible_for_bastion(rift: &RiftSource) -> bool {
    wasteland_eligible_for_bastion(
        rift,
        ConnectedWasteland {
            total_corrupted_blocks: rift.corrupted_blocks,
            total_area_radius_sq: rift.max_radius_sq,
            max_deepen_radius: rift.deepen_radius,
            max_ring_radius: rift.ring_radius,
            total_bastions_placed: rift.bastions_placed,
            total_outposts_placed: rift.outposts_placed,
            member_count: 1,
        },
    )
}

pub(crate) fn overworld_player_positions(host: &dyn ServerHost) -> Vec<[i32; 3]> {
    host.players()
        .server_players()
        .into_iter()
        .filter(|p| {
            p.dimension(host)
                .is_some_and(|d| d.to_string() == OVERWORLD)
        })
        .filter_map(|p| {
            let pos = p.entity().position(host)?;
            Some([
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ])
        })
        .collect()
}

pub fn all_players_far_from(players: &[[i32; 3]], pos: [i32; 3], min_dist: i64) -> bool {
    let min_sq = min_dist * min_dist;
    players.iter().all(|p| horiz_dist_sq(*p, pos) >= min_sq)
}

#[cfg(test)]
pub fn area_metrics_qualify(
    quart_corrupted_count: usize,
    nether_surface_count: usize,
    water_count: usize,
    total_samples: usize,
) -> bool {
    if total_samples == 0 || water_count > 0 {
        return false;
    }
    quart_corrupted_count * 25 >= total_samples * 23 && nether_surface_count * 25 >= total_samples * 20
}

/// True when `(x, z)` is safely outside every Rift epicenter and Citadel footprint so
/// Bastions only ever spawn on the corrupted outskirts.
pub fn site_outside_epicenters(state: &RiftState, cx: i32, cz: i32) -> bool {
    let min_sq = MIN_BASTION_PORTAL_DIST * MIN_BASTION_PORTAL_DIST;
    let clear_rifts = state
        .rifts
        .iter()
        .all(|r| horiz_dist_sq(r.center, [cx, 64, cz]) >= min_sq);
    let clear_citadels = state
        .citadels
        .iter()
        .all(|c| horiz_dist_sq(*c, [cx, 64, cz]) >= min_sq);
    let out_sq = 210 * 210;
    let clear_outposts = state
        .outposts
        .iter()
        .all(|o| horiz_dist_sq(o.center, [cx, 64, cz]) >= out_sq);
    clear_rifts && clear_citadels && clear_outposts
}

fn find_bastion_site(
    host: &dyn ServerHost,
    ow: LevelRef,
    state: &RiftState,
    rift: &RiftSource,
    wasteland_radius_sq: i64,
    overworld_players: &[[i32; 3]],
) -> Option<([i32; 3], NetherFlavor, u64)> {
    let radius = ((rift.max_radius_sq.max(wasteland_radius_sq) as f64).sqrt() as i32)
        .max(rift.ring_radius);
    let inner = MIN_BASTION_PORTAL_DIST as i32;
    if radius < inner + 6 {
        return None;
    }
    let outer = (radius - 8).max(inner + 4);

    for attempt in 0..48u64 {
        let h = spatial_hash(
            rift.center[0],
            rift.bastions_placed as i32,
            rift.center[2],
            state.tick ^ attempt.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        let angle = ((h & 0xFFFF) as f64 / 65535.0) * std::f64::consts::TAU;
        let span = (outer - inner + 1).max(1) as u64;
        let dist = inner + (((h >> 16) % span) as i32);
        let cx = rift.center[0] + (angle.cos() * f64::from(dist)).round() as i32;
        let cz = rift.center[2] + (angle.sin() * f64::from(dist)).round() as i32;

        if horiz_dist_sq([cx, 64, cz], [0, 64, 0]) < 80 * 80 {
            continue;
        }
        if !site_outside_epicenters(state, cx, cz) {
            continue;
        }
        if state
            .bastions
            .iter()
            .any(|b| dist_sq(b.center, [cx, 64, cz]) < MIN_BASTION_SPACING * MIN_BASTION_SPACING)
        {
            continue;
        }
        if !all_players_far_from(
            overworld_players,
            [cx + 8, 64, cz + 8],
            MIN_PLAYER_DIST_FOR_BASTION,
        ) {
            continue;
        }
        if !state.is_quart_corrupted([cx + 8, rift.center[1], cz + 8]) {
            continue;
        }

        // If the entire candidate footprint is already loaded, validate slope, liquid, and
        // biome immediately so bad sites never waste a forced-chunk staging cycle.
        let corners_loaded = [(-8, -8), (-8, 24), (24, -8), (24, 24), (8, 8)]
            .into_iter()
            .all(|(dx, dz)| ow.is_loaded(host, [cx + dx, 64, cz + dz]));
        if corners_loaded {
            let dummy = PendingBastion {
                rift_id: rift.id,
                origin: [cx, rift.center[1], cz],
                flavor: rift.flavor,
                roll: h,
                forced_chunks: Vec::new(),
                queued_tick: state.tick,
            };
            if let Some((resolved_origin, resolved_flavor)) =
                validate_and_resolve_bastion_origin(host, ow, state, &dummy)
            {
                return Some((resolved_origin, resolved_flavor, h));
            }
            continue;
        }

        return Some(([cx, rift.center[1], cz], rift.flavor, h));
    }

    None
}

fn validate_and_resolve_bastion_origin(
    host: &dyn ServerHost,
    ow: LevelRef,
    state: &RiftState,
    pending: &PendingBastion,
) -> Option<([i32; 3], NetherFlavor)> {
    let cx = pending.origin[0];
    let cz = pending.origin[2];

    let mut probe_cols = Vec::with_capacity(25);
    for dx in [-8, 0, 8, 16, 24] {
        for dz in [-8, 0, 8, 16, 24] {
            probe_cols.push((cx + dx, cz + dz));
        }
    }

    let heights = host
        .surface_heights(OVERWORLD, &probe_cols, Heightmap::MotionBlockingNoLeaves)
        .ok()?;
    if heights.iter().any(Option::is_none) {
        return None;
    }
    let hs: Vec<i32> = heights.into_iter().flatten().collect();
    let min_h = *hs.iter().min()?;
    let max_h = *hs.iter().max()?;
    let avg_h = hs.iter().sum::<i32>() / (hs.len() as i32);
    if max_h - min_h > 22 || avg_h < 46 || avg_h > 165 {
        return None;
    }

    let mut quart_corrupt = 0usize;
    let mut nether_surface = 0usize;
    let mut water_hits = 0usize;
    let mut lava_hits = 0usize;
    let mut biome_counts = [0usize; 5];

    for (idx, (px, pz)) in probe_cols.iter().enumerate() {
        let sy = hs[idx] - 1;
        let p = [*px, sy, *pz];
        if state.is_quart_corrupted(p) {
            quart_corrupt += 1;
        }
        if let Some(bname) = ow.biome_at(host, [*px, sy.clamp(-56, 200), *pz])
            && let Some(bf) = NetherFlavor::from_name(&bname)
        {
            biome_counts[bf.to_u8() as usize] += 1;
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
                nether_surface += 1;
            }
        }
        if let Some(top_key) = ow.block(host, [*px, hs[idx], *pz])
            && is_water_like(&top_key.id(host))
        {
            water_hits += 1;
        }
    }

    if water_hits > 2 || lava_hits > 6 || quart_corrupt < 15 || nether_surface < 13 {
        return None;
    }

    let flavor = select_dominant_bastion_biome(&biome_counts, probe_cols.len()).or_else(|| {
        if biome_counts[NetherFlavor::BasaltDeltas.to_u8() as usize] > 6 {
            return None;
        }
        let non_basalt_total: usize = [
            NetherFlavor::CrimsonForest,
            NetherFlavor::WarpedForest,
            NetherFlavor::SoulSandValley,
            NetherFlavor::NetherWastes,
        ]
        .iter()
        .map(|f| biome_counts[f.to_u8() as usize])
        .sum();
        if non_basalt_total < 10 {
            return None;
        }
        [
            NetherFlavor::CrimsonForest,
            NetherFlavor::WarpedForest,
            NetherFlavor::SoulSandValley,
            NetherFlavor::NetherWastes,
        ]
        .into_iter()
        .max_by_key(|f| biome_counts[f.to_u8() as usize])
    })?;

    let mut sorted = hs;
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let base_y = (median - 2).clamp(OVERWORLD_MIN_Y + 8, OVERWORLD_MAX_Y - 36);
    Some(([cx, base_y, cz], flavor))
}

fn stage_pending_bastion(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    state: &mut RiftState,
    rift_id: u64,
    origin: [i32; 3],
    flavor: NetherFlavor,
    roll: u64,
) {
    let ccx = (origin[0] + 8) >> 4;
    let ccz = (origin[2] + 8) >> 4;
    let mut forced_chunks = Vec::with_capacity(25);
    for dx in -2..=2 {
        for dz in -2..=2 {
            let chunk = [ccx + dx, ccz + dz];
            if let Some(chunk_ref) = ow.chunk_ref(host, chunk)
                && chunk_ref.set_forced(host, true)
            {
                forced_chunks.push(chunk);
            }
        }
    }

    state.pending_bastion = Some(PendingBastion {
        rift_id,
        origin,
        flavor,
        roll,
        forced_chunks,
        queued_tick: state.tick,
    });
}

fn process_pending_bastion(host: &mut dyn ServerHost, ow: LevelRef, state: &mut RiftState) {
    let Some(pending) = state.pending_bastion.clone() else {
        return;
    };

    // Abort cleanly if an Overworld player approached before construction began.
    let players = overworld_player_positions(host);
    if !all_players_far_from(
        &players,
        [pending.origin[0] + 8, pending.origin[1], pending.origin[2] + 8],
        MIN_PLAYER_DIST_FOR_BASTION,
    ) {
        release_bastion_chunks(host, ow, state);
        return;
    }

    // Timeout safety if chunks cannot load after 12 seconds.
    if state.tick.saturating_sub(pending.queued_tick) > 240 {
        release_bastion_chunks(host, ow, state);
        return;
    }

    let all_loaded = !pending.forced_chunks.is_empty()
        && pending
            .forced_chunks
            .iter()
            .all(|[cx, cz]| ow.is_loaded(host, [cx << 4, 64, cz << 4]));
    if !all_loaded {
        return;
    }

    state.pending_bastion = None;

    let Some((resolved_origin, resolved_flavor)) =
        validate_and_resolve_bastion_origin(host, ow, state, &pending)
    else {
        state.bastion_release_chunks = pending.forced_chunks;
        state.bastion_release_ttl = 6;
        return;
    };

    let cmd = format!(
        "execute in minecraft:overworld run place jigsaw minecraft:bastion/starts minecraft:empty 4 {} {} {}",
        resolved_origin[0], resolved_origin[1], resolved_origin[2]
    );
    let placed_jigsaw = host.commands().run_command_with_output(&cmd).success;

    if placed_jigsaw {
        scrub_and_ground_bastion(host, ow, resolved_origin, resolved_flavor);
    } else {
        build_fallback_bastion_keep(host, ow, resolved_origin, resolved_flavor, pending.roll);
    }

    mark_bastion_footprint_biomes(host, ow, state, resolved_origin, resolved_flavor);

    if let Some(rift) = state.rifts.iter_mut().find(|r| r.id == pending.rift_id) {
        rift.bastions_placed += 1;
    }
    state.bastions.push(BastionSite {
        center: resolved_origin,
        flavor: resolved_flavor,
    });
    state.bastion_release_chunks = pending.forced_chunks;
    state.bastion_release_ttl = 6;
    state.dirty = true;

    for player in host.players().server_players() {
        let Some(dim) = player.dimension(host) else {
            continue;
        };
        if dim.to_string() != OVERWORLD {
            continue;
        }
        let Some(pos) = player.entity().position(host) else {
            continue;
        };
        if horiz_dist_sq([pos[0] as i32, 64, pos[2] as i32], resolved_origin) <= 340 * 340 {
            let _ = player.tell(
                host,
                Text::literal(
                    "[Rift Bleed] A heavy blackstone rumble echoes somewhere deep within the corrupted lands...",
                ),
            );
        }
    }
}

pub fn is_technical_block(short: &str) -> bool {
    matches!(
        short,
        "jigsaw"
            | "structure_block"
            | "structure_void"
            | "command_block"
            | "repeating_command_block"
            | "chain_command_block"
            | "barrier"
    )
}

fn is_bastion_masonry(short: &str) -> bool {
    matches!(
        short,
        "blackstone"
            | "polished_blackstone"
            | "polished_blackstone_bricks"
            | "cracked_polished_blackstone_bricks"
            | "chiseled_polished_blackstone"
            | "gilded_blackstone"
            | "polished_basalt"
            | "basalt"
            | "smooth_basalt"
            | "nether_bricks"
            | "cracked_nether_bricks"
            | "gold_block"
    )
}

pub(crate) fn is_fillable_terrain_void(short: &str) -> bool {
    is_open_space(short)
        || is_water_like(short)
        || matches!(short, "lava" | "flowing_lava" | "fire" | "soul_fire")
}

/// Scrubs any leftover jigsaw/structure/command/barrier blocks around `origin`
/// and extrudes weathered blackstone foundations down to solid ground so no part floats.
fn scrub_and_ground_bastion(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    origin: [i32; 3],
    flavor: NetherFlavor,
) {
    let Some(air) = host.block_state_id("minecraft:air") else {
        return;
    };
    let Some(blackstone) = host.block_state_id("minecraft:blackstone") else {
        return;
    };
    let cracked = host
        .block_state_id("minecraft:cracked_polished_blackstone_bricks")
        .unwrap_or(blackstone);
    let basalt = host
        .block_state_id("minecraft:basalt")
        .unwrap_or(blackstone);

    let radius = 34i32;
    let mut cols: Vec<(i32, i32)> = Vec::with_capacity(((radius * 2 + 1) * (radius * 2 + 1)) as usize);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let x = origin[0] + dx;
            let z = origin[2] + dz;
            if ow.is_loaded(host, [x, 64, z]) {
                cols.push((x, z));
            }
        }
    }
    if cols.is_empty() {
        return;
    }

    let below: u32 = 56;
    let above: u32 = 4;
    let span = (below + above) as usize;

    let Ok(col_blocks) = host.read_columns(OVERWORLD, &cols, Heightmap::WorldSurface, (below, above))
    else {
        return;
    };

    let first_col = cols
        .iter()
        .enumerate()
        .find_map(|(i, c)| col_blocks.bases[i].map(|b| (*c, b)));
    let base_is_bottom = first_col.is_some_and(|(col, b)| {
        host.surface_heights(OVERWORLD, &[col], Heightmap::WorldSurface)
            .ok()
            .and_then(|hs| hs.first().copied().flatten())
            .is_none_or(|surf| b <= surf - (below as i32) + 1)
    });

    let tech_flags: Vec<bool> = col_blocks
        .palette
        .iter()
        .map(|s| {
            let id = s.block().id(host);
            is_technical_block(strip_ns(&id))
        })
        .collect();
    let masonry_flags: Vec<bool> = col_blocks
        .palette
        .iter()
        .map(|s| {
            let id = s.block().id(host);
            is_bastion_masonry(strip_ns(&id))
        })
        .collect();

    let mut tech_scrubs: Vec<([i32; 3], BlockState)> = Vec::new();
    let mut pier_runs: Vec<BlockRun> = Vec::new();
    let min_masonry_y = origin[1] - 8;
    let max_masonry_y = origin[1] + 44;

    if col_blocks.blocks.len() == cols.len() * span {
        for (ci, &(x, z)) in cols.iter().enumerate() {
            let Some(base_val) = col_blocks.bases[ci] else {
                continue;
            };
            let base_y = if base_is_bottom {
                base_val
            } else {
                base_val - (below as i32)
            };
            let slice = &col_blocks.blocks[ci * span..(ci + 1) * span];
            let mut lowest_masonry: Option<i32> = None;

            for (dy, &p_idx) in slice.iter().enumerate() {
                let idx = p_idx as usize;
                let y = base_y + (dy as i32);
                if tech_flags.get(idx).copied().unwrap_or(false) {
                    let pos = [x, y, z];
                    let solid_neighbors = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .into_iter()
                        .filter(|(ox, oz)| {
                            ow.block(host, [x + ox, y, z + oz])
                                .map(|k| k.id(host))
                                .is_some_and(|b| {
                                    let s = strip_ns(&b);
                                    !is_technical_block(s) && !is_fillable_terrain_void(s)
                                })
                        })
                        .count();
                    let repl = if solid_neighbors >= 2 { blackstone } else { air };
                    tech_scrubs.push((pos, repl));
                }
                if y >= min_masonry_y
                    && y <= max_masonry_y
                    && masonry_flags.get(idx).copied().unwrap_or(false)
                {
                    lowest_masonry = Some(lowest_masonry.map_or(y, |cur| cur.min(y)));
                }
            }

            if let Some(floor_y) = lowest_masonry {
                let stop_y = (floor_y - 36).max(OVERWORLD_MIN_Y + 1);
                let mut ground_top = floor_y;
                for y in (stop_y..floor_y).rev() {
                    let Some(k) = ow.block(host, [x, y, z]) else {
                        break;
                    };
                    let b = k.id(host);
                    if !is_fillable_terrain_void(strip_ns(&b)) {
                        break;
                    }
                    ground_top = y;
                }
                if ground_top < floor_y {
                    let h = spatial_hash(x, ground_top, z, 0xB457_1001) % 20;
                    let pal_idx = if flavor == NetherFlavor::BasaltDeltas && h < 7 {
                        2
                    } else if h < 4 {
                        1
                    } else if h == 19 {
                        2
                    } else {
                        0
                    };
                    pier_runs.push(BlockRun {
                        x,
                        z,
                        y: ground_top,
                        height: (floor_y - ground_top) as u32,
                        surface: None,
                        block: pal_idx,
                        only: None,
                    });
                }
            }
        }
    }

    for (pos, repl) in tech_scrubs {
        let _ = ow.set_block(host, pos, repl, BlockUpdateFlags::CLIENTS);
    }

    if !pier_runs.is_empty() {
        let edit = BlockEdit {
            palette: vec![blackstone, cracked, basalt],
            filters: Vec::new(),
            runs: pier_runs,
        };
        let _ = host.edit_blocks(OVERWORLD, &edit);
    }
}

/// Clean fallback ruined blackstone bastion keep + magma core if `/place jigsaw`
/// cannot resolve a start piece cleanly.
fn build_fallback_bastion_keep(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    origin: [i32; 3],
    flavor: NetherFlavor,
    roll: u64,
) {
    let Some(blackstone) = host.block_state_id("minecraft:blackstone") else {
        return;
    };
    let bricks = host
        .block_state_id("minecraft:polished_blackstone_bricks")
        .unwrap_or(blackstone);
    let cracked = host
        .block_state_id("minecraft:cracked_polished_blackstone_bricks")
        .unwrap_or(blackstone);
    let gilded = host
        .block_state_id("minecraft:gilded_blackstone")
        .unwrap_or(blackstone);
    let basalt = host
        .block_state_id("minecraft:polished_basalt")
        .unwrap_or(blackstone);
    let magma = host
        .block_state_id("minecraft:magma_block")
        .unwrap_or(blackstone);
    let air = host.block_state_id("minecraft:air").unwrap_or(blackstone);

    let mut runs = Vec::new();
    let half = 9i32;
    let wall_h = 12i32;

    for dx in -half..=half {
        for dz in -half..=half {
            let x = origin[0] + dx;
            let z = origin[2] + dz;
            let edge = dx.abs() == half || dz.abs() == half;
            let corner = dx.abs() >= half - 1 && dz.abs() >= half - 1;
            let h = spatial_hash(x, origin[1], z, roll);

            // Grounded pier downward into solid terrain.
            let mut down_y = origin[1] - 1;
            for y in ((origin[1] - 24).max(OVERWORLD_MIN_Y + 2)..origin[1]).rev() {
                let b = ow.block(host, [x, y, z]).map(|k| k.id(host)).unwrap_or_default();
                if !is_fillable_terrain_void(strip_ns(&b)) {
                    break;
                }
                down_y = y;
            }
            if down_y < origin[1] {
                runs.push(BlockRun {
                    x,
                    z,
                    y: down_y,
                    height: (origin[1] - down_y) as u32,
                    surface: None,
                    block: if flavor == NetherFlavor::BasaltDeltas { 4 } else { 0 },
                    only: None,
                });
            }

            // Courtyard floor.
            let floor_idx = if dx.abs() <= 2 && dz.abs() <= 2 {
                5
            } else if h % 12 == 0 {
                3
            } else if h % 3 == 0 {
                2
            } else {
                1
            };
            runs.push(BlockRun {
                x,
                z,
                y: origin[1],
                height: 1,
                surface: None,
                block: floor_idx,
                only: None,
            });

            // Interior clearance or crenellated outer ramparts / corner towers.
            if edge || corner {
                let top_h = if corner {
                    wall_h + 3
                } else if h % 5 == 0 {
                    wall_h - 2
                } else {
                    wall_h
                };
                runs.push(BlockRun {
                    x,
                    z,
                    y: origin[1] + 1,
                    height: top_h as u32,
                    surface: None,
                    block: if corner { 4 } else if h % 4 == 0 { 2 } else { 1 },
                    only: None,
                });
            } else {
                runs.push(BlockRun {
                    x,
                    z,
                    y: origin[1] + 1,
                    height: (wall_h + 3) as u32,
                    surface: None,
                    block: 6,
                    only: None,
                });
            }
        }
    }

    let edit = BlockEdit {
        palette: vec![blackstone, bricks, cracked, gilded, basalt, magma, air],
        filters: Vec::new(),
        runs,
    };
    let _ = host.edit_blocks(OVERWORLD, &edit);

    // Spawn biome-appropriate garrison inside the courtyard.
    let garrison: &[&str] = if flavor == NetherFlavor::CrimsonForest {
        &[
            "minecraft:piglin_brute",
            "minecraft:piglin_brute",
            "minecraft:piglin",
            "minecraft:hoglin",
            "minecraft:hoglin",
        ]
    } else {
        &[
            "minecraft:piglin_brute",
            "minecraft:piglin_brute",
            "minecraft:piglin",
            "minecraft:piglin",
            "minecraft:piglin",
        ]
    };
    for (idx, kind) in garrison.iter().copied().enumerate() {
        let mut nbt = Compound::new();
        nbt.insert("IsImmuneToZombification".into(), mod_api::Tag::Byte(1));
        nbt.insert("PersistenceRequired".into(), mod_api::Tag::Byte(1));
        if strip_ns(kind) == "hoglin" {
            nbt.insert("CannotBeHunted".into(), mod_api::Tag::Byte(1));
        }
        let ox = f64::from(origin[0]) + ((idx as f64) - 2.0) * 2.0;
        let oz = f64::from(origin[2]) + (((idx % 2) as f64) - 0.5) * 2.5;
        if let Some(eid) = host.summon(OVERWORLD, kind, [ox, f64::from(origin[1] + 1), oz], nbt)
            && let Some(ent) = host.entity(eid)
        {
            let _ = ent.add_tag(host, "rift_bleed:nether_ally");
        }
    }
}

fn mark_bastion_footprint_biomes(
    host: &mut dyn ServerHost,
    ow: LevelRef,
    state: &mut RiftState,
    origin: [i32; 3],
    flavor: NetherFlavor,
) {
    if !is_valid_bastion_biome(flavor) {
        return;
    }
    for x in (origin[0] - 48..=origin[0] + 48).step_by(4) {
        for z in (origin[2] - 48..=origin[2] + 48).step_by(4) {
            let p = [x, origin[1], z];
            // Only fill gaps; preserve adjacent already-painted biomes seamlessly.
            if !state.is_quart_corrupted(p) && state.mark_quart_corrupted(p) {
                paint_biome_column(ow, host, x, z, flavor);
            }
        }
    }
    let _ = OVERWORLD_MAX_Y;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::build_ring_columns;

    fn sample_rift() -> RiftSource {
        RiftSource {
            id: 1,
            center: [200, 64, 200],
            active_portal: true,
            contained: false,
            flavor: NetherFlavor::CrimsonForest,
            age_ticks: 20_000,
            corrupted_blocks: 260_000,
            max_radius_sq: 120 * 120,
            ring_radius: 120,
            ring_columns: build_ring_columns(200, 200, 60),
            active_column: None,
            deepen_radius: 28,
            deepen_columns: Vec::new(),
            max_deepen_reached: 28,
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
    fn bastion_requires_heavy_deep_corruption_and_rarity_limits() {
        let mut rift = sample_rift();
        rift.max_radius_sq = 120 * 120;
        rift.ring_radius = 120;
        assert!(rift_eligible_for_bastion(&rift));

        let mut small = sample_rift();
        small.corrupted_blocks = 80_000;
        small.max_radius_sq = 120 * 120;
        assert!(!rift_eligible_for_bastion(&small));

        let mut mid_small = sample_rift();
        mid_small.corrupted_blocks = 120_000;
        assert!(!rift_eligible_for_bastion(&mid_small));

        let mut shallow = sample_rift();
        shallow.deepen_radius = 10;
        shallow.max_radius_sq = 120 * 120;
        assert!(!rift_eligible_for_bastion(&shallow));

        rift.contained = true;
        assert!(!rift_eligible_for_bastion(&rift));

        rift.contained = false;
        rift.bastions_placed = 1;
        assert!(!rift_eligible_for_bastion(&rift));
        rift.corrupted_blocks = 360_000;
        rift.ring_radius = 116;
        assert!(rift_eligible_for_bastion(&rift));

        rift.pacified = true;
        assert!(!rift_eligible_for_bastion(&rift));
        rift.pacified = false;

        rift.bastions_placed = 2;
        assert!(!rift_eligible_for_bastion(&rift));

        // Giant spreading wastelands dynamically unlock 3rd+ Bastions whenever territory expands.
        rift.corrupted_blocks = 650_000;
        rift.ring_radius = 140;
        assert!(rift_eligible_for_bastion(&rift));

        // Connected wasteland pools corrupted territory across touching rifts for Bastion unlocks.
        let mut r1 = sample_rift();
        r1.corrupted_blocks = 80_000;
        r1.max_radius_sq = 100 * 100;
        let mut r2 = sample_rift();
        r2.id = 2;
        r2.center = [260, 64, 200];
        r2.corrupted_blocks = 80_000;
        r2.max_radius_sq = 35 * 35;

        let mut st = RiftState::new();
        st.rifts.push(r1);
        st.rifts.push(r2);
        assert!(!rift_eligible_for_bastion(&st.rifts[0]));
        let combined = st.connected_wasteland_for(0);
        assert!(wasteland_eligible_for_bastion(&st.rifts[0], combined));

        // Pacified rifts never contribute Bastion unlock credit to a newly lit portal,
        // and Bastions never spawn near a portal epicenter.
        st.rifts[1].pacified = true;
        assert!(!site_outside_epicenters(&st, 220, 210));
        assert!(!site_outside_epicenters(&st, 280, 200));
        assert!(site_outside_epicenters(&st, 80, 150));
        let isolated = st.connected_wasteland_for(0);
        assert_eq!(isolated.total_corrupted_blocks, 80_000);
        assert!(!wasteland_eligible_for_bastion(&st.rifts[0], isolated));
    }

    #[test]
    fn bastion_refuses_to_appear_near_players_or_uncorrupted_area() {
        let near_player = [[240, 64, 240]];
        let far_player = [[500, 64, 500]];
        assert!(!all_players_far_from(&near_player, [200, 64, 200], 112));
        assert!(all_players_far_from(&far_player, [200, 64, 200], 112));
        assert!(all_players_far_from(&[], [200, 64, 200], 112));

        assert!(!area_metrics_qualify(25, 12, 0, 25));
        assert!(!area_metrics_qualify(24, 22, 1, 25));
        assert!(area_metrics_qualify(24, 21, 0, 25));
    }

    #[test]
    fn bastions_require_valid_non_basalt_matching_biome() {
        assert!(is_valid_bastion_biome(NetherFlavor::CrimsonForest));
        assert!(is_valid_bastion_biome(NetherFlavor::WarpedForest));
        assert!(is_valid_bastion_biome(NetherFlavor::SoulSandValley));
        assert!(is_valid_bastion_biome(NetherFlavor::NetherWastes));
        assert!(!is_valid_bastion_biome(NetherFlavor::BasaltDeltas));

        // Any Basalt Deltas presence or split biome (<80%) rejects Bastion placement.
        let mut counts = [0usize; 5];
        counts[NetherFlavor::CrimsonForest.to_u8() as usize] = 24;
        counts[NetherFlavor::BasaltDeltas.to_u8() as usize] = 1;
        assert_eq!(select_dominant_bastion_biome(&counts, 25), None);

        counts = [0usize; 5];
        counts[NetherFlavor::CrimsonForest.to_u8() as usize] = 14;
        counts[NetherFlavor::WarpedForest.to_u8() as usize] = 11;
        assert_eq!(select_dominant_bastion_biome(&counts, 25), None);

        counts = [0usize; 5];
        counts[NetherFlavor::SoulSandValley.to_u8() as usize] = 22;
        counts[NetherFlavor::NetherWastes.to_u8() as usize] = 3;
        assert_eq!(
            select_dominant_bastion_biome(&counts, 25),
            Some(NetherFlavor::SoulSandValley)
        );
    }
}
