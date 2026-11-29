use crate::types::{NetherFlavor, OVERWORLD, OVERWORLD_MAX_Y, OVERWORLD_MIN_Y, spatial_hash};
use mod_api::{
    ClientHost, ComputeFogColorEvent, FogData, FogType, Heightmap, LevelRef, Music, MusicEvent,
    ParticleKey, ParticleOptions, RenderFogEvent, RenderLevelStage, RenderLevelStageEvent,
    WorldDepth, WorldQuad,
};
use std::f64::consts::TAU;

const CLOUD_FADE_START_Y: f32 = 188.0;
const CLOUD_FADE_END_Y: f32 = 222.0;
const RGB_TEMPORAL_RATE: f32 = 0.05;
const INTENSITY_TEMPORAL_RATE: f32 = 0.045;
const CLOUD_TEMPORAL_RATE: f32 = 0.032;
const QUART_RADIUS: i32 = 6;
const NEIGHBORHOOD_SIGMA_SQ_2: f32 = 340.0;
const VEIL_ANGLES: usize = 16;
const VEIL_RADII: [f64; 4] = [26.0, 50.0, 80.0, 114.0];
const MAX_BORDER_VEILS: usize = 28;

#[derive(Clone, Copy, Debug)]
pub struct ParticlePalette {
    pub ash: ParticleKey,
    pub crimson_spore: ParticleKey,
    pub warped_spore: ParticleKey,
    pub white_ash: ParticleKey,
    pub flame: ParticleKey,
    pub small_flame: ParticleKey,
    pub large_smoke: ParticleKey,
    pub smoke: ParticleKey,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderHazeCell {
    pub x: f64,
    pub ground_y: f64,
    pub z: f64,
    pub rgb: [f32; 3],
    pub is_edge: bool,
    pub density: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ClientAtmosphere {
    pub client_level: Option<LevelRef>,
    pub in_overworld: bool,
    pub intensity: f32,
    pub target_intensity: f32,
    pub cloud_suppress: f32,
    pub blended_rgb: [f32; 3],
    pub current_rgb: [f32; 3],
    pub has_rgb: bool,
    pub dominant_flavor: Option<NetherFlavor>,
    pub camera_y: f32,
    pub camera_yaw: f32,
    pub camera_pos: [f64; 3],
    pub height_above_ground: f32,
    pub tick_counter: u64,
    pub last_sample_tick: u64,
    pub last_sample_pos: Option<[i32; 3]>,
    pub cached_sample: Option<NeighborhoodSample>,
    pub cached_ground_y: Option<i32>,
    pub last_veil_tick: u64,
    pub last_veil_pos: Option<[i32; 2]>,
    pub border_veils: Vec<BorderHazeCell>,
    pub look_corrupt_factor: f32,
    pub look_rgb: [f32; 3],
    pub has_look_rgb: bool,
}

pub fn fog_target_rgb(flavor: NetherFlavor) -> [f32; 3] {
    match flavor {
        NetherFlavor::CrimsonForest => [0.28, 0.06, 0.05],
        NetherFlavor::WarpedForest => [0.06, 0.10, 0.16],
        NetherFlavor::SoulSandValley => [0.13, 0.17, 0.20],
        NetherFlavor::BasaltDeltas => [0.22, 0.18, 0.21],
        NetherFlavor::NetherWastes => [0.25, 0.08, 0.04],
    }
}

/// Keeps thick Nether sky/fog taint active on corrupted terrain at ANY altitude
/// (including high Y=200+ mountains) and while below the cloud layer, only clearing
/// smoothly when flying high above BOTH clouds (`Y = 188..222`) AND terrain (`> 48` blocks up).
pub fn altitude_smog_factor(camera_y: f32, height_above_ground: f32) -> f32 {
    if height_above_ground <= 48.0 || camera_y <= CLOUD_FADE_START_Y {
        return 1.0;
    }
    if camera_y >= CLOUD_FADE_END_Y {
        return 0.0;
    }
    let t = (camera_y - CLOUD_FADE_START_Y) / (CLOUD_FADE_END_Y - CLOUD_FADE_START_Y);
    let smooth = t * t * (3.0 - 2.0 * t);
    (1.0 - smooth).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NeighborhoodSample {
    pub corrupt_fraction: f32,
    pub blended_rgb: [f32; 3],
    pub dominant_flavor: Option<NetherFlavor>,
}

/// Samples a 13x13 Gaussian-weighted neighborhood anchored to Minecraft's actual 4-block biome quarts
/// around `(cam_x, cam_z)` using continuous sub-block camera distances so walking across any border
/// transitions smoothly over ~40 blocks with zero discrete grid snaps.
pub fn blend_biome_neighborhood<F>(
    cam_x: f32,
    cam_z: f32,
    previous_flavor: Option<NetherFlavor>,
    mut sample_fn: F,
) -> NeighborhoodSample
where
    F: FnMut(i32, i32) -> Option<NetherFlavor>,
{
    let base_qx = (cam_x / 4.0).floor() as i32;
    let base_qz = (cam_z / 4.0).floor() as i32;
    let mut total_weight = 0.0f32;
    let mut corrupt_weight = 0.0f32;
    let mut rgb_sum = [0.0f32; 3];
    let mut flavor_weights = [0.0f32; 5];

    for dqx in -QUART_RADIUS..=QUART_RADIUS {
        let sx = (base_qx + dqx) * 4 + 2;
        let dx = sx as f32 - cam_x;
        for dqz in -QUART_RADIUS..=QUART_RADIUS {
            let sz = (base_qz + dqz) * 4 + 2;
            let dz = sz as f32 - cam_z;
            let d2 = dx * dx + dz * dz;
            let weight = (-d2 / NEIGHBORHOOD_SIGMA_SQ_2).exp();
            total_weight += weight;

            if let Some(flavor) = sample_fn(sx, sz) {
                corrupt_weight += weight;
                let c = fog_target_rgb(flavor);
                rgb_sum[0] += c[0] * weight;
                rgb_sum[1] += c[1] * weight;
                rgb_sum[2] += c[2] * weight;
                flavor_weights[flavor.to_u8() as usize] += weight;
            }
        }
    }

    if corrupt_weight <= 0.0 || total_weight <= 0.0 {
        return NeighborhoodSample {
            corrupt_fraction: 0.0,
            blended_rgb: [0.0; 3],
            dominant_flavor: None,
        };
    }

    let blended_rgb = [
        rgb_sum[0] / corrupt_weight,
        rgb_sum[1] / corrupt_weight,
        rgb_sum[2] / corrupt_weight,
    ];

    let mut best_idx = 0usize;
    let mut best_w = -1.0f32;
    for (idx, &w) in flavor_weights.iter().enumerate() {
        if w > best_w {
            best_w = w;
            best_idx = idx;
        }
    }

    // Apply mild hysteresis so dominant music/particle flavor never flips rapidly on a 50/50 seam.
    let dominant_flavor = if let Some(prev) = previous_flavor {
        let prev_w = flavor_weights[prev.to_u8() as usize];
        if prev_w > 0.0 && prev_w * 1.15 >= best_w {
            Some(prev)
        } else {
            Some(NetherFlavor::from_u8(best_idx as u8))
        }
    } else {
        Some(NetherFlavor::from_u8(best_idx as u8))
    };

    NeighborhoodSample {
        corrupt_fraction: (corrupt_weight / total_weight).clamp(0.0, 1.0),
        blended_rgb,
        dominant_flavor,
    }
}

/// Maps raw regional corruption density `[0..1]` onto visual haze strength `[0..1]`:
/// keeps freshly lit portals (`<= 10%` of the surrounding region) completely clear of fog
/// and builds smoothly from light shimmer to dense hell-smog as corruption grows larger.
pub fn haze_response(fraction: f32) -> f32 {
    let x = ((fraction - 0.10) / 0.85).clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)).clamp(0.0, 1.0)
}

pub fn step_smoothed_rgb(current: &mut [f32; 3], initialized: &mut bool, target: [f32; 3], rate: f32) {
    if !*initialized {
        *current = target;
        *initialized = true;
        return;
    }
    for i in 0..3 {
        current[i] += (target[i] - current[i]) * rate;
    }
}

pub fn step_client_atmosphere_values(
    atmo: &mut ClientAtmosphere,
    sample: NeighborhoodSample,
    camera_y: f32,
    height_above_ground: f32,
) {
    atmo.camera_y = camera_y;
    atmo.height_above_ground = height_above_ground;

    let alt_factor = altitude_smog_factor(camera_y, height_above_ground);
    let shaped = haze_response(sample.corrupt_fraction);
    atmo.target_intensity = (shaped * alt_factor).clamp(0.0, 1.0);
    atmo.intensity += (atmo.target_intensity - atmo.intensity) * INTENSITY_TEMPORAL_RATE;

    // Suppress Overworld clouds smoothly in sync with regional corruption maturity.
    let target_cloud_suppress = shaped;
    atmo.cloud_suppress += (target_cloud_suppress - atmo.cloud_suppress) * CLOUD_TEMPORAL_RATE;
    if target_cloud_suppress >= 0.995 && atmo.cloud_suppress >= 0.995 {
        atmo.cloud_suppress = 1.0;
    }

    if sample.corrupt_fraction > 0.0 {
        atmo.blended_rgb = sample.blended_rgb;
        atmo.dominant_flavor = sample.dominant_flavor;
        step_smoothed_rgb(
            &mut atmo.current_rgb,
            &mut atmo.has_rgb,
            atmo.blended_rgb,
            RGB_TEMPORAL_RATE,
        );
    } else if atmo.intensity < 0.002 {
        atmo.intensity = 0.0;
        atmo.has_rgb = false;
        atmo.dominant_flavor = None;
    }
    if atmo.cloud_suppress < 0.001 && target_cloud_suppress <= 0.0 {
        atmo.cloud_suppress = 0.0;
    }
}

pub fn tick_client_atmosphere(
    atmo: &mut ClientAtmosphere,
    host: &mut dyn ClientHost,
    particles: Option<&ParticlePalette>,
) {
    atmo.tick_counter = atmo.tick_counter.wrapping_add(1);

    if atmo.client_level.is_none() {
        atmo.client_level = host.local_player().and_then(|p| p.level(host));
    }

    let Some(level) = atmo.client_level else {
        atmo.in_overworld = false;
        atmo.intensity = 0.0;
        atmo.target_intensity = 0.0;
        atmo.has_rgb = false;
        atmo.dominant_flavor = None;
        atmo.border_veils.clear();
        atmo.look_corrupt_factor = 0.0;
        atmo.has_look_rgb = false;
        return;
    };

    atmo.in_overworld = level.dimension_id() == OVERWORLD;
    if !atmo.in_overworld {
        atmo.intensity = 0.0;
        atmo.target_intensity = 0.0;
        atmo.cloud_suppress = 0.0;
        atmo.has_rgb = false;
        atmo.dominant_flavor = None;
        atmo.border_veils.clear();
        atmo.look_corrupt_factor = 0.0;
        atmo.has_look_rgb = false;
        return;
    }

    let Some(camera) = host.camera() else {
        return;
    };

    atmo.camera_pos = camera.position;
    atmo.camera_yaw = camera.yaw;

    let px = camera.position[0].floor() as i32;
    let py = camera.position[1].floor() as i32;
    let pz = camera.position[2].floor() as i32;

    let moved_far = atmo.last_sample_pos.is_none_or(|p| {
        (px - p[0]).abs() >= 1 || (pz - p[2]).abs() >= 1 || (py - p[1]).abs() >= 3
    });
    let stale_tick = atmo.tick_counter.saturating_sub(atmo.last_sample_tick) >= 2;

    if atmo.cached_sample.is_none() || moved_far || stale_tick {
        let ground_y = host
            .client_surface_heights(&[(px, pz)], Heightmap::MotionBlocking)
            .ok()
            .and_then(|v| v.first().copied().flatten())
            .unwrap_or(py - 4);
        let probe_y = py.clamp(OVERWORLD_MIN_Y + 4, OVERWORLD_MAX_Y - 4);
        let sample = blend_biome_neighborhood(
            camera.position[0] as f32,
            camera.position[2] as f32,
            atmo.dominant_flavor,
            |sx, sz| {
                level
                    .client_biome(host, [sx, probe_y, sz])
                    .or_else(|| level.client_biome(host, [sx, 64, sz]))
                    .and_then(|b| NetherFlavor::from_name(&b))
            },
        );
        atmo.cached_ground_y = Some(ground_y);
        atmo.cached_sample = Some(sample);
        atmo.last_sample_pos = Some([px, py, pz]);
        atmo.last_sample_tick = atmo.tick_counter;
    }

    let ground_y = atmo.cached_ground_y.unwrap_or(py - 4);
    let height_above_ground = (camera.position[1] as f32 - ground_y as f32).max(0.0);
    let Some(sample) = atmo.cached_sample else {
        return;
    };

    step_client_atmosphere_values(
        atmo,
        sample,
        camera.position[1] as f32,
        height_above_ground,
    );

    // Refresh surrounding corrupted border & horizon veil cells every 8 ticks or 4 blocks moved.
    let veil_moved = atmo
        .last_veil_pos
        .is_none_or(|p| (px - p[0]).abs() >= 4 || (pz - p[1]).abs() >= 4);
    let veil_stale = atmo.tick_counter.saturating_sub(atmo.last_veil_tick) >= 8;
    if veil_moved || veil_stale {
        sample_border_veils(atmo, level, host, px, pz);
        atmo.last_veil_pos = Some([px, pz]);
        atmo.last_veil_tick = atmo.tick_counter;
    }

    update_directional_look_haze(atmo, camera.position, camera.yaw);

    if atmo.intensity > 0.08 {
        spawn_heat_haze_particles(host, camera.position, atmo, particles);
    }
    if atmo.intensity <= 0.55 && !atmo.border_veils.is_empty() {
        spawn_border_smog_particles(host, camera.position, atmo, particles);
    }
}

fn local_cluster_density(level: LevelRef, host: &dyn ClientHost, sx: i32, sz: i32) -> f32 {
    const CLUSTER: [i32; 3] = [-10, 0, 10];
    let mut hits = 0.0f32;
    for dx in CLUSTER {
        for dz in CLUSTER {
            if level
                .client_biome(host, [sx + dx, 68, sz + dz])
                .or_else(|| level.client_biome(host, [sx + dx, 80, sz + dz]))
                .and_then(|b| NetherFlavor::from_name(&b))
                .is_some()
            {
                hits += 1.0;
            }
        }
    }
    (hits / 9.0).clamp(0.0, 1.0)
}

fn sample_border_veils(
    atmo: &mut ClientAtmosphere,
    level: LevelRef,
    host: &mut dyn ClientHost,
    px: i32,
    pz: i32,
) {
    let mut hits: Vec<(i32, i32, NetherFlavor, bool, f32)> = Vec::with_capacity(MAX_BORDER_VEILS);
    for a_idx in 0..VEIL_ANGLES {
        if hits.len() >= MAX_BORDER_VEILS {
            break;
        }
        let ang = (a_idx as f64) * (TAU / (VEIL_ANGLES as f64));
        let cos_a = ang.cos();
        let sin_a = ang.sin();
        let mut saw_clean = false;
        let mut per_ray = 0usize;

        for &rad in &VEIL_RADII {
            let sx = px + (cos_a * rad).round() as i32;
            let sz = pz + (sin_a * rad).round() as i32;
            let flavor = level
                .client_biome(host, [sx, 68, sz])
                .or_else(|| level.client_biome(host, [sx, 80, sz]))
                .and_then(|b| NetherFlavor::from_name(&b));
            if let Some(fl) = flavor {
                let cluster = local_cluster_density(level, host, sx, sz);
                let eff_density = haze_response(cluster);
                if eff_density > 0.02 {
                    hits.push((sx, sz, fl, saw_clean || per_ray == 0, eff_density));
                    per_ray += 1;
                    if per_ray >= 2 || hits.len() >= MAX_BORDER_VEILS {
                        break;
                    }
                }
            } else {
                saw_clean = true;
            }
        }
    }

    atmo.border_veils.clear();
    if hits.is_empty() {
        return;
    }

    let coords: Vec<(i32, i32)> = hits.iter().map(|(x, z, _, _, _)| (*x, *z)).collect();
    let heights = host
        .client_surface_heights(&coords, Heightmap::MotionBlockingNoLeaves)
        .ok();
    for (idx, (sx, sz, fl, is_edge, density)) in hits.into_iter().enumerate() {
        let gy = heights
            .as_ref()
            .and_then(|hs| hs.get(idx).copied().flatten())
            .unwrap_or(64);
        atmo.border_veils.push(BorderHazeCell {
            x: f64::from(sx) + 0.5,
            ground_y: f64::from(gy),
            z: f64::from(sz) + 0.5,
            rgb: fog_target_rgb(fl),
            is_edge,
            density,
        });
    }
}

pub fn update_directional_look_haze(
    atmo: &mut ClientAtmosphere,
    cam_pos: [f64; 3],
    yaw_deg: f32,
) {
    let yr = f64::from(yaw_deg).to_radians();
    let fwd_x = -yr.sin();
    let fwd_z = yr.cos();

    let mut w_sum = 0.0f32;
    let mut rgb_sum = [0.0f32; 3];

    for cell in &atmo.border_veils {
        if cell.density <= 0.02 {
            continue;
        }
        let dx = cell.x - cam_pos[0];
        let dz = cell.z - cam_pos[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < 6.0 || dist > 130.0 {
            continue;
        }
        let dot = ((dx * fwd_x + dz * fwd_z) / dist) as f32;
        if dot <= 0.12 {
            continue;
        }
        let dist_w = (1.0 - (dist as f32 / 130.0)).clamp(0.0, 1.0);
        let cone_w = ((dot - 0.12) / 0.88).clamp(0.0, 1.0);
        let edge_boost = if cell.is_edge { 1.2 } else { 0.85 };
        let w = cone_w * dist_w * edge_boost * cell.density;
        w_sum += w;
        rgb_sum[0] += cell.rgb[0] * w;
        rgb_sum[1] += cell.rgb[1] * w;
        rgb_sum[2] += cell.rgb[2] * w;
    }

    let alt_fade = altitude_smog_factor(atmo.camera_y, atmo.height_above_ground);
    let inside_suppress = (1.0 - atmo.intensity * 0.85).clamp(0.0, 1.0);
    let target = (w_sum * 0.40).clamp(0.0, 1.0) * inside_suppress * alt_fade;
    atmo.look_corrupt_factor += (target - atmo.look_corrupt_factor) * 0.06;
    if atmo.look_corrupt_factor < 0.002 && target <= 0.0 {
        atmo.look_corrupt_factor = 0.0;
    }

    if w_sum > 0.001 {
        let avg_rgb = [rgb_sum[0] / w_sum, rgb_sum[1] / w_sum, rgb_sum[2] / w_sum];
        step_smoothed_rgb(&mut atmo.look_rgb, &mut atmo.has_look_rgb, avg_rgb, 0.07);
    } else if atmo.look_corrupt_factor <= 0.002 {
        atmo.has_look_rgb = false;
    }
}

fn spawn_border_smog_particles(
    host: &mut dyn ClientHost,
    cam_pos: [f64; 3],
    atmo: &ClientAtmosphere,
    particles: Option<&ParticlePalette>,
) {
    let Some(pal) = particles else {
        return;
    };
    let count = atmo.border_veils.len();
    if count == 0 {
        return;
    }
    let burst = 4usize.min(count * 2);
    let seed = atmo.tick_counter;

    for i in 0..burst {
        let idx = ((seed as usize).wrapping_mul(5) + i * 3) % count;
        let cell = atmo.border_veils[idx];
        let dx = cell.x - cam_pos[0];
        let dz = cell.z - cam_pos[2];
        let d2 = dx * dx + dz * dz;
        if !(14.0 * 14.0..=98.0 * 98.0).contains(&d2) {
            continue;
        }
        let h = spatial_hash(
            cell.x as i32,
            (seed & 0x7FFF_FFFF) as i32,
            cell.z as i32,
            0x71E0_3B19 ^ (i as u64),
        );
        let jx = ((h & 0xFF) as f64 / 255.0 - 0.5) * 14.0;
        let jz = (((h >> 8) & 0xFF) as f64 / 255.0 - 0.5) * 14.0;
        let jy = (((h >> 16) & 0xFF) as f64 / 255.0) * 24.0;
        let at = [cell.x + jx, cell.ground_y + 0.8 + jy, cell.z + jz];
        let vel = [0.0, 0.045, 0.0];

        let key = match h % 6 {
            0..=1 => pal.large_smoke,
            2 => pal.smoke,
            3 => pal.ash,
            4 => pal.white_ash,
            _ => pal.crimson_spore,
        };
        let _ = host.add_particle(&ParticleOptions::simple(key), at, vel);
        if (h % 9) == 0 {
            host.flame_particle([cell.x + jx * 0.5, cell.ground_y + 1.5, cell.z + jz * 0.5], false);
        }
    }
}

fn spawn_heat_haze_particles(
    host: &mut dyn ClientHost,
    cam_pos: [f64; 3],
    atmo: &ClientAtmosphere,
    particles: Option<&ParticlePalette>,
) {
    let Some(flavor) = atmo.dominant_flavor else {
        return;
    };

    let burst = ((atmo.intensity * 7.0).round() as usize).clamp(1, 7);
    let seed = atmo.tick_counter;

    for i in 0..burst {
        let h = spatial_hash(
            cam_pos[0].floor() as i32 + i as i32,
            (seed & 0x7FFF_FFFF) as i32,
            cam_pos[2].floor() as i32 - i as i32,
            0x4A2E_0001 ^ (i as u64),
        );
        let dx = ((h & 0xFF) as f64 / 255.0 - 0.5) * 24.0;
        let dz = (((h >> 8) & 0xFF) as f64 / 255.0 - 0.5) * 24.0;
        let dy = (((h >> 16) & 0xFF) as f64 / 255.0 - 0.25) * 14.0;
        let at = [cam_pos[0] + dx, cam_pos[1] + dy, cam_pos[2] + dz];
        let vel = [0.0, 0.025, 0.0];

        if let Some(pal) = particles {
            let key = match (flavor, h % 5) {
                (NetherFlavor::CrimsonForest, 0..=1) => Some(pal.crimson_spore),
                (NetherFlavor::WarpedForest, 0..=1) => Some(pal.warped_spore),
                (NetherFlavor::BasaltDeltas, 0..=1) => Some(pal.white_ash),
                (NetherFlavor::SoulSandValley, 0..=1) => Some(pal.ash),
                (_, 2) => Some(pal.large_smoke),
                (_, 3) => Some(pal.ash),
                _ => None,
            };
            if let Some(k) = key {
                let _ = host.add_particle(&ParticleOptions::simple(k), at, vel);
                continue;
            }
        }

        if (h % 5) == 0 {
            let soul = flavor == NetherFlavor::SoulSandValley;
            host.flame_particle(at, soul);
        }
    }
}

pub fn apply_fog_color(atmo: &ClientAtmosphere, event: &mut ComputeFogColorEvent<'_>) {
    if !atmo.in_overworld || event.fog_type != FogType::Atmospheric {
        return;
    }

    if atmo.has_rgb && atmo.intensity > 0.002 {
        let weight = atmo.intensity.clamp(0.0, 0.94);
        for i in 0..3 {
            event.rgb[i] = event.rgb[i] * (1.0 - weight) + atmo.current_rgb[i] * weight;
        }
    }

    // Outside looking in: softly tint distant horizon toward the looming hell-smog!
    let look_weight = (atmo.look_corrupt_factor * (1.0 - atmo.intensity) * 0.52).clamp(0.0, 0.52);
    if atmo.has_look_rgb && look_weight > 0.005 {
        for i in 0..3 {
            event.rgb[i] = event.rgb[i] * (1.0 - look_weight) + atmo.look_rgb[i] * look_weight;
        }
    }
}

/// Computes a smooth, distance-aware `cloud_end` fade from vanilla Overworld clouds (`base_cloud`)
/// through horizon -> overhead cloud distance (`|196 - camera_y|`) -> `0.0`, avoiding instant cloud
/// pop-in/pop-out when crossing a large vanilla cloud render distance.
pub fn compute_cloud_end(base_cloud: f32, camera_y: f32, cloud_suppress: f32) -> f32 {
    let base = base_cloud.max(0.0);
    let w = cloud_suppress.clamp(0.0, 1.0);
    if w <= 0.0 || base <= 0.0 {
        return base;
    }
    if w >= 1.0 {
        return 0.0;
    }
    let smoothstep = |u: f32| {
        let c = u.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;

    let overhead = (196.0 - camera_y).abs().max(24.0);
    let horizon_edge = (overhead * 3.8).min(base);
    let inner_edge = (overhead * 0.45).min(horizon_edge);

    if w < 0.30 {
        lerp(base, horizon_edge, smoothstep(w / 0.30))
    } else if w < 0.90 {
        lerp(horizon_edge, inner_edge, smoothstep((w - 0.30) / 0.60))
    } else {
        lerp(inner_edge, 0.0, smoothstep((w - 0.90) / 0.10))
    }
}

pub fn compute_fog_targets(
    baseline: (f32, f32, f32, f32, f32, f32),
    intensity: f32,
    camera_y: f32,
    cloud_suppress: f32,
    look_corrupt_factor: f32,
) -> (f32, f32, f32, f32, f32, f32) {
    let (base_es, base_ee, base_rs, base_re, base_sky, base_cloud) = baseline;
    let t = intensity.clamp(0.0, 1.0);
    let depth_t = ((55.0 - camera_y) / 95.0).clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32, w: f32| a + (b - a) * w;

    // Deep hell-smog destination distances; t == 0 matches live Overworld baseline with zero jump.
    let target_es = (22.0 - 8.0 * depth_t).min(base_es);
    let target_ee = (114.0 - 28.0 * depth_t).min(base_ee);
    let target_rs = (36.0 - 10.0 * depth_t).min(base_rs);
    let target_re = (152.0 - 38.0 * depth_t).min(base_re);
    let target_sky = 52.0f32.min(base_sky);

    // Combine inside-hell intensity with external looking-into-hell horizon haze smoothly.
    let look_eff = (look_corrupt_factor * (1.0 - t) * 0.42).clamp(0.0, 0.42);
    let w_horizon = (t + (1.0 - t) * look_eff).clamp(0.0, 1.0);
    // Keep foreground crisp (`t` governs close `start`, while `w_horizon` eases distant haze & sky).
    let w_near = t;

    let env_s = lerp(base_es, target_es, w_near).min(base_es);
    let env_e = lerp(base_ee, target_ee, w_horizon).min(base_ee);
    let rd_s = lerp(base_rs, target_rs, w_near).min(base_rs);
    let rd_e = lerp(base_re, target_re, w_horizon).min(base_re);
    let sky_e = lerp(base_sky, target_sky, w_horizon).min(base_sky);
    let cloud_cap = compute_cloud_end(base_cloud, camera_y, cloud_suppress);

    (env_s, env_e, rd_s, rd_e, sky_e, cloud_cap)
}

pub fn apply_render_fog(atmo: &ClientAtmosphere, event: &mut RenderFogEvent<'_>) {
    if !atmo.in_overworld || event.fog_type != FogType::Atmospheric {
        return;
    }
    if atmo.intensity <= 0.002 && atmo.cloud_suppress <= 0.001 && atmo.look_corrupt_factor <= 0.004 {
        return;
    }

    let fog: &mut FogData = event.fog;
    let baseline = (
        fog.environmental_start,
        fog.environmental_end,
        fog.render_distance_start,
        fog.render_distance_end,
        fog.sky_end,
        fog.cloud_end,
    );
    let (env_s, env_e, rd_s, rd_e, sky_e, cloud_e) = compute_fog_targets(
        baseline,
        atmo.intensity,
        atmo.camera_y,
        atmo.cloud_suppress,
        atmo.look_corrupt_factor,
    );
    if atmo.intensity > 0.002 || atmo.look_corrupt_factor > 0.004 {
        fog.environmental_start = env_s;
        fog.environmental_end = env_e.max(fog.environmental_start + 1.0);
        fog.render_distance_start = rd_s;
        fog.render_distance_end = rd_e.max(fog.render_distance_start + 1.0);
        fog.sky_end = sky_e.max(0.0);
    }
    if atmo.cloud_suppress > 0.001 {
        fog.cloud_end = cloud_e.max(0.0);
    }
}

#[inline]
fn pack_argb(alpha: f32, rgb: [f32; 3]) -> u32 {
    let a = ((alpha.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    let r = ((rgb[0].clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    let g = ((rgb[1].clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    let b = ((rgb[2].clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    (a << 24) | (r << 16) | (g << 8) | b
}

/// Computes translucent smog alpha levels for the AfterSky veil: dense enough on the horizon
/// while keeping Sun, Moon and bright Stars partially visible through mid-sky/zenith volcanic haze.
pub fn compute_sky_smog_alphas(intensity: f32) -> (f32, f32, f32) {
    let t = intensity.clamp(0.0, 1.0);
    let horizon = 0.64 * t;
    let mid_sky = 0.45 * t;
    let zenith = 0.38 * t;
    (horizon, mid_sky, zenith)
}

/// Computes world-space fade for border haze curtains so crossing into corruption has zero pop.
pub fn border_curtain_alpha(
    dist: f64,
    interior_intensity: f32,
    is_edge: bool,
    cell_density: f32,
) -> f32 {
    let near_fade = ((dist as f32 - 12.0) / 22.0).clamp(0.0, 1.0);
    let far_fade = (1.0 - ((dist as f32 - 92.0) / 44.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let inside_scale = (1.0 - interior_intensity * 0.68).clamp(0.24, 1.0);
    let base = if is_edge { 0.28 } else { 0.20 };
    base * near_fade * far_fade * inside_scale * cell_density.clamp(0.0, 1.0)
}

pub fn apply_render_level_stage(atmo: &ClientAtmosphere, event: &mut RenderLevelStageEvent<'_>) {
    if !atmo.in_overworld {
        return;
    }
    let usage = event.draw.usage();
    let avail = usage.quad_capacity.saturating_sub(usage.quads) as usize;
    if avail == 0 {
        return;
    }

    let cam = event.view.camera;
    if !cam.iter().all(|v| v.is_finite()) {
        return;
    }
    let time = ((event.view.game_time as f64) + f64::from(event.view.partial_tick)) * 0.004;

    match event.stage {
        RenderLevelStage::AfterSky => {
            if atmo.intensity <= 0.003 && atmo.look_corrupt_factor <= 0.005 {
                return;
            }
            let mut quads: Vec<WorldQuad> = Vec::with_capacity(58);
            let r_dome = 18.0f64;

            if atmo.intensity > 0.003 {
                let base_rgb = if atmo.has_rgb {
                    atmo.current_rgb
                } else {
                    fog_target_rgb(NetherFlavor::NetherWastes)
                };
                // Blend sky smog warm crimson-ash so stars/sun dim smoothly behind a smoky veil.
                let smog_rgb = [
                    (base_rgb[0] * 1.15 + 0.06).min(1.0),
                    (base_rgb[1] * 0.95 + 0.03).min(1.0),
                    (base_rgb[2] * 0.90 + 0.03).min(1.0),
                ];
                let wisp_rgb = [
                    (base_rgb[0] * 0.68).min(1.0),
                    (base_rgb[1] * 0.62).min(1.0),
                    (base_rgb[2] * 0.62).min(1.0),
                ];
                let (a_hor, a_mid, a_zen) = compute_sky_smog_alphas(atmo.intensity);

                let bands = [
                    (-0.30f64, 0.42f64, pack_argb(a_hor, smog_rgb)),
                    (0.38f64, 1.08f64, pack_argb(a_mid, smog_rgb)),
                    (1.04f64, 1.54f64, pack_argb(a_zen, smog_rgb)),
                ];
                let segs = 12usize;
                for (el_lo, el_hi, color) in bands {
                    let r_lo = r_dome * el_lo.cos();
                    let y_lo = r_dome * el_lo.sin();
                    let r_hi = r_dome * el_hi.cos();
                    let y_hi = r_dome * el_hi.sin();
                    for s in 0..segs {
                        let a0 = (s as f64) * (TAU / (segs as f64));
                        let a1 = ((s + 1) as f64) * (TAU / (segs as f64));
                        quads.push(WorldQuad::new(
                            [
                                [cam[0] + a0.cos() * r_hi, cam[1] + y_hi, cam[2] + a0.sin() * r_hi],
                                [cam[0] + a0.cos() * r_lo, cam[1] + y_lo, cam[2] + a0.sin() * r_lo],
                                [cam[0] + a1.cos() * r_lo, cam[1] + y_lo, cam[2] + a1.sin() * r_lo],
                                [cam[0] + a1.cos() * r_hi, cam[1] + y_hi, cam[2] + a1.sin() * r_hi],
                            ],
                            color,
                            WorldDepth::ThroughWalls,
                        ));
                    }
                }

                // Animated drifting dark-smog streaks rolling across Sun, Moon & Stars.
                let rw = 16.5f64;
                for i in 0..6usize {
                    let center_a = time * (0.45 + (i as f64) * 0.08) + (i as f64) * (TAU / 6.0);
                    let half_da = 0.34f64;
                    let el_lo = 0.25 + ((i % 3) as f64) * 0.30;
                    let el_hi = el_lo + 0.34;
                    let pulse = 0.8 + 0.2 * (time * 1.3 + i as f64).sin() as f32;
                    let c = pack_argb(0.18 * atmo.intensity * pulse, wisp_rgb);
                    let (a0, a1) = (center_a - half_da, center_a + half_da);
                    let r_lo = rw * el_lo.cos();
                    let y_lo = rw * el_lo.sin();
                    let r_hi = rw * el_hi.cos();
                    let y_hi = rw * el_hi.sin();
                    quads.push(WorldQuad::new(
                        [
                            [cam[0] + a0.cos() * r_hi, cam[1] + y_hi, cam[2] + a0.sin() * r_hi],
                            [cam[0] + a0.cos() * r_lo, cam[1] + y_lo, cam[2] + a0.sin() * r_lo],
                            [cam[0] + a1.cos() * r_lo, cam[1] + y_lo, cam[2] + a1.sin() * r_lo],
                            [cam[0] + a1.cos() * r_hi, cam[1] + y_hi, cam[2] + a1.sin() * r_hi],
                        ],
                        c,
                        WorldDepth::ThroughWalls,
                    ));
                }
            }

            // Smooth continuous crossfade for directional external horizon glow (no hard if/else cutoff).
            let look_glow = atmo.look_corrupt_factor * (1.0 - atmo.intensity).clamp(0.0, 1.0);
            if look_glow > 0.005 {
                let base_rgb = if atmo.has_look_rgb {
                    atmo.look_rgb
                } else {
                    fog_target_rgb(NetherFlavor::NetherWastes)
                };
                let (el_lo, el_hi) = (-0.24f64, 0.44f64);
                let (r_lo, y_lo) = (r_dome * el_lo.cos(), r_dome * el_lo.sin());
                let (r_hi, y_hi) = (r_dome * el_hi.cos(), r_dome * el_hi.sin());
                let yr = f64::from(atmo.camera_yaw).to_radians();
                let fwd_x = -yr.sin();
                let fwd_z = yr.cos();
                let segs = 16usize;

                for s in 0..segs {
                    let a0 = (s as f64) * (TAU / (segs as f64));
                    let a1 = ((s + 1) as f64) * (TAU / (segs as f64));
                    let mid_a = 0.5 * (a0 + a1);
                    let align = (mid_a.cos() * fwd_x + mid_a.sin() * fwd_z) as f32;
                    if align <= 0.12 {
                        continue;
                    }
                    let sector_w = ((align - 0.12) / 0.88).clamp(0.0, 1.0);
                    let alpha = 0.34 * look_glow * sector_w;
                    if alpha <= 0.004 {
                        continue;
                    }
                    quads.push(WorldQuad::new(
                        [
                            [cam[0] + a0.cos() * r_hi, cam[1] + y_hi, cam[2] + a0.sin() * r_hi],
                            [cam[0] + a0.cos() * r_lo, cam[1] + y_lo, cam[2] + a0.sin() * r_lo],
                            [cam[0] + a1.cos() * r_lo, cam[1] + y_lo, cam[2] + a1.sin() * r_lo],
                            [cam[0] + a1.cos() * r_hi, cam[1] + y_hi, cam[2] + a1.sin() * r_hi],
                        ],
                        pack_argb(alpha, base_rgb),
                        WorldDepth::ThroughWalls,
                    ));
                }
            }

            if !quads.is_empty() {
                let count = quads.len().min(avail);
                let _ = event.draw.quads(&quads[..count]);
            }
        }
        RenderLevelStage::AfterTranslucentBlocks => {
            if atmo.border_veils.is_empty() {
                return;
            }
            let alt_fade = altitude_smog_factor(atmo.camera_y, atmo.height_above_ground);
            if alt_fade <= 0.02 {
                return;
            }
            let mut quads: Vec<WorldQuad> = Vec::with_capacity(atmo.border_veils.len() * 2);

            for (idx, cell) in atmo.border_veils.iter().enumerate() {
                let dx = cell.x - cam[0];
                let dz = cell.z - cam[2];
                let dist = (dx * dx + dz * dz).sqrt();
                if dist < 12.0 || dist > 136.0 {
                    continue;
                }
                let alpha =
                    border_curtain_alpha(dist, atmo.intensity, cell.is_edge, cell.density) * alt_fade;
                if alpha <= 0.008 {
                    continue;
                }
                let nx = dx / dist;
                let nz = dz / dist;
                // Horizontal billboard tangent perpendicular to look direction.
                let (tx, tz) = (-nz, nx);
                let sway = (time * 0.8 + (idx as f64) * 0.7).sin() * 2.2;
                let wx = cell.x + tx * sway;
                let wz = cell.z + tz * sway;

                // Tall upper smog curtain veiling corrupted hills & structures from afar.
                let hw_tall = if cell.is_edge { 18.0 } else { 24.0 };
                let (y_bot, y_top) = (cell.ground_y - 3.0, cell.ground_y + 44.0);
                quads.push(WorldQuad::new(
                    [
                        [wx - tx * hw_tall, y_top, wz - tz * hw_tall],
                        [wx - tx * hw_tall, y_bot, wz - tz * hw_tall],
                        [wx + tx * hw_tall, y_bot, wz + tz * hw_tall],
                        [wx + tx * hw_tall, y_top, wz + tz * hw_tall],
                    ],
                    pack_argb(alpha, cell.rgb),
                    WorldDepth::Tested,
                ));

                // Lower dense brimstone heat-haze apron hugging the corrupted terrain edge.
                let glow_rgb = [
                    (cell.rgb[0] * 1.18 + 0.04).min(1.0),
                    (cell.rgb[1] * 1.05 + 0.02).min(1.0),
                    (cell.rgb[2] * 0.95).min(1.0),
                ];
                let hw_low = 15.5;
                let (ly_bot, ly_top) = (cell.ground_y - 2.0, cell.ground_y + 16.0);
                quads.push(WorldQuad::new(
                    [
                        [wx - tx * hw_low, ly_top, wz - tz * hw_low],
                        [wx - tx * hw_low, ly_bot, wz - tz * hw_low],
                        [wx + tx * hw_low, ly_bot, wz + tz * hw_low],
                        [wx + tx * hw_low, ly_top, wz + tz * hw_low],
                    ],
                    pack_argb(alpha * 0.82, glow_rgb),
                    WorldDepth::Tested,
                ));
            }

            if !quads.is_empty() {
                let count = quads.len().min(avail);
                let _ = event.draw.quads(&quads[..count]);
            }
        }
        _ => {}
    }
}

pub fn select_nether_music(atmo: &ClientAtmosphere, current: Option<&str>) -> Option<Music> {
    if !atmo.in_overworld || atmo.intensity < 0.20 {
        return None;
    }
    if let Some(cur) = current
        && (cur == "minecraft:music.menu"
            || cur.starts_with("minecraft:music.dragon")
            || cur.starts_with("minecraft:music.under_water"))
    {
        return None;
    }
    let flavor = atmo.dominant_flavor?;
    let desired = flavor.music_event();
    let replace = current != Some(desired);
    Some(Music::new(desired, 900, 3200, replace))
}

pub fn apply_nether_music(atmo: &ClientAtmosphere, event: &mut MusicEvent<'_>) {
    let cur_id = event.music.as_ref().map(|m| m.sound.as_str());
    if let Some(desired) = select_nether_music(atmo, cur_id) {
        *event.music = Some(desired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_biome_border_blends_sky_color_smoothly_without_snap() {
        // West of x=0 is Crimson Forest, East of x=0 is Warped Forest.
        let crimson = fog_target_rgb(NetherFlavor::CrimsonForest);
        let warped = fog_target_rgb(NetherFlavor::WarpedForest);

        let mut atmo = ClientAtmosphere {
            in_overworld: true,
            ..ClientAtmosphere::default()
        };

        let sample_at = |x: f32, prev: Option<NetherFlavor>| {
            blend_biome_neighborhood(x, 0.0, prev, |sx, _sz| {
                if sx < 0 {
                    Some(NetherFlavor::CrimsonForest)
                } else {
                    Some(NetherFlavor::WarpedForest)
                }
            })
        };

        // Stabilize deep inside Crimson Forest.
        for _ in 0..80 {
            let s = sample_at(-36.0, atmo.dominant_flavor);
            step_client_atmosphere_values(&mut atmo, s, 70.0, 2.0);
        }
        let start_rgb = atmo.current_rgb;
        assert!((start_rgb[0] - crimson[0]).abs() < 0.01);

        // Step across the seam block by block: consecutive red/blue deltas must be small & smooth.
        let mut prev_r = start_rgb[0];
        let mut prev_b = start_rgb[2];
        for x in -32..=34 {
            let s = sample_at(x as f32, atmo.dominant_flavor);
            step_client_atmosphere_values(&mut atmo, s, 70.0, 2.0);
            let dr = (atmo.current_rgb[0] - prev_r).abs();
            let db = (atmo.current_rgb[2] - prev_b).abs();
            assert!(
                dr < 0.015 && db < 0.015,
                "sky color snapped at x={x}: dr={dr}, db={db}"
            );
            prev_r = atmo.current_rgb[0];
            prev_b = atmo.current_rgb[2];
        }

        // Continuing inside Warped Forest smoothly converges toward warped RGB.
        for _ in 0..160 {
            let s = sample_at(36.0, atmo.dominant_flavor);
            step_client_atmosphere_values(&mut atmo, s, 70.0, 2.0);
        }
        assert!((atmo.current_rgb[0] - warped[0]).abs() < 0.01);
        assert!((atmo.current_rgb[2] - warped[2]).abs() < 0.01);
    }

    #[test]
    fn smog_stays_thick_well_above_terrain_until_reaching_clouds() {
        assert_eq!(altitude_smog_factor(70.0, 6.0), 1.0);
        assert_eq!(altitude_smog_factor(140.0, 76.0), 1.0);
        assert_eq!(altitude_smog_factor(185.0, 120.0), 1.0);
        // Standing on a high corrupted mountain peak (Y=240, 2 blocks off ground) keeps full sky!
        assert_eq!(altitude_smog_factor(240.0, 2.0), 1.0);
        let mid_cloud = altitude_smog_factor(205.0, 140.0);
        assert!(mid_cloud > 0.1 && mid_cloud < 0.9);
        assert_eq!(altitude_smog_factor(225.0, 160.0), 0.0);
    }

    #[test]
    fn nether_music_overrides_overworld_but_preserves_menu_and_dragon() {
        let atmo = ClientAtmosphere {
            in_overworld: true,
            intensity: 0.8,
            dominant_flavor: Some(NetherFlavor::BasaltDeltas),
            ..ClientAtmosphere::default()
        };
        let picked = select_nether_music(&atmo, Some("minecraft:music.overworld.plains")).unwrap();
        assert_eq!(picked.sound, "minecraft:music.nether.basalt_deltas");
        assert!(select_nether_music(&atmo, Some("minecraft:music.menu")).is_none());
        assert!(select_nether_music(&atmo, Some("minecraft:music.dragon")).is_none());
    }

    #[test]
    fn hides_clouds_and_keeps_wide_sight_distance_with_mild_depth_contrast() {
        let baseline = (200.0, 256.0, 230.0, 256.0, 256.0, 256.0);
        let mut atmo = ClientAtmosphere {
            in_overworld: true,
            ..ClientAtmosphere::default()
        };
        let full_nether = NeighborhoodSample {
            corrupt_fraction: 1.0,
            blended_rgb: [0.28, 0.06, 0.05],
            dominant_flavor: Some(NetherFlavor::CrimsonForest),
        };
        for _ in 0..240 {
            step_client_atmosphere_values(&mut atmo, full_nether, 230.0, 160.0);
        }
        // Even high in the sky (intensity -> 0), Nether-corrupted ground suppresses clouds to 0.
        let (_, _, _, _, _, cloud_end) =
            compute_fog_targets(baseline, atmo.intensity, 230.0, atmo.cloud_suppress, 0.0);
        assert!(cloud_end < 0.5, "expected clouds suppressed over full nether, got {cloud_end}");

        // Large vanilla cloud range (2048 blocks) fades smoothly through overhead distance (~128)
        // across w=0.3..0.9 instead of popping all overhead clouds in one frame near w=0.95.
        let c_mid = compute_cloud_end(2048.0, 68.0, 0.60);
        let c_hi = compute_cloud_end(2048.0, 68.0, 0.85);
        assert!(c_mid > 120.0 && c_mid < 500.0 && c_hi > 40.0 && c_hi < c_mid);

        // Surface sight stays comfortable (~114+ env_end) while sky_end pulls down to veil the sky cleanly.
        let (surf_s, surf_e, _, surf_rd, surf_sky, _) =
            compute_fog_targets(baseline, 1.0, 68.0, 1.0, 0.0);
        let (deep_s, deep_e, _, deep_rd, _, _) =
            compute_fog_targets(baseline, 1.0, -40.0, 1.0, 0.0);
        assert!(surf_s >= 20.0 && surf_e >= 110.0 && surf_rd >= 145.0 && surf_sky <= 56.0);
        assert!(deep_e >= 80.0 && deep_e < surf_e && deep_s < surf_s && deep_rd < surf_rd);
    }

    #[test]
    fn portal_alone_stays_clear_and_walking_out_transitions_smoothly_without_snap() {
        let baseline = (200.0, 256.0, 230.0, 256.0, 256.0, 256.0);
        // 1. Newly placed portal (tiny 4x4 quart corrupted near 0,0) -> virtually zero haze!
        let tiny_portal = blend_biome_neighborhood(2.0, 2.0, None, |sx, sz| {
            if sx >= 0 && sx < 4 && sz >= 0 && sz < 4 {
                Some(NetherFlavor::CrimsonForest)
            } else {
                None
            }
        });
        assert_eq!(
            haze_response(tiny_portal.corrupt_fraction),
            0.0,
            "fresh portal patch must not trigger immediate fog (fraction={})",
            tiny_portal.corrupt_fraction
        );

        // 2. Half-plane Nether (x <= 0 corrupted) -> walking from deep inside (-36) to clean (+36)
        // must transition smoothly from thick haze -> vanilla baseline without sudden snaps!
        let mut atmo = ClientAtmosphere {
            in_overworld: true,
            ..ClientAtmosphere::default()
        };
        let deep_sample = blend_biome_neighborhood(-36.0, 0.0, None, |sx, _| {
            (sx <= 0).then_some(NetherFlavor::CrimsonForest)
        });
        for _ in 0..240 {
            step_client_atmosphere_values(&mut atmo, deep_sample, 68.0, 2.0);
        }
        assert!(atmo.intensity > 0.92);

        let cloud_baseline = (200.0, 256.0, 230.0, 256.0, 256.0, 2048.0);
        let mut prev_env_s =
            compute_fog_targets(cloud_baseline, atmo.intensity, 68.0, atmo.cloud_suppress, 0.0).0;
        let mut saw_mid_clouds = false;
        for x in -36..=44 {
            let s = blend_biome_neighborhood(x as f32, 0.0, atmo.dominant_flavor, |sx, _| {
                (sx <= 0).then_some(NetherFlavor::CrimsonForest)
            });
            for _ in 0..4 {
                step_client_atmosphere_values(&mut atmo, s, 68.0, 2.0);
            }
            let (cur_env_s, _, _, _, _, cur_cloud_e) =
                compute_fog_targets(cloud_baseline, atmo.intensity, 68.0, atmo.cloud_suppress, 0.0);
            let jump = (cur_env_s - prev_env_s).abs();
            assert!(
                jump <= 12.0,
                "fog snapped across exit border at x={x}: prev={prev_env_s}, cur={cur_env_s}, int={}",
                atmo.intensity
            );
            if cur_cloud_e > 90.0 && cur_cloud_e < 450.0 {
                saw_mid_clouds = true;
            }
            prev_env_s = cur_env_s;
        }
        assert!(saw_mid_clouds, "clouds should fade smoothly back through overhead range on exit");
        for _ in 0..260 {
            let clean = blend_biome_neighborhood(60.0, 0.0, atmo.dominant_flavor, |_, _| None);
            step_client_atmosphere_values(&mut atmo, clean, 68.0, 2.0);
        }
        let (final_es, _, _, _, final_sky, final_cloud) =
            compute_fog_targets(baseline, atmo.intensity, 68.0, atmo.cloud_suppress, 0.0);
        assert!((final_es - baseline.0).abs() < 0.01);
        assert!((final_sky - baseline.4).abs() < 0.01);
        assert!((final_cloud - baseline.5).abs() < 0.01);
    }

    #[test]
    fn sky_smog_partially_veils_celestials_and_external_look_haze_activates_only_facing_hell() {
        let baseline = (200.0, 256.0, 230.0, 256.0, 256.0, 256.0);
        let (a_hor, a_mid, a_zen) = compute_sky_smog_alphas(1.0);
        // Sun/moon/stars stay partially visible through overhead smog, denser toward horizon.
        assert!(a_zen > 0.25 && a_zen < 0.60);
        assert!(a_mid > a_zen && a_mid < 0.65);
        assert!(a_hor > a_mid && a_hor < 0.85);

        // Border haze curtain smoothly fades to 0 right up close so entering never pops.
        assert_eq!(border_curtain_alpha(12.0, 0.0, true, 1.0), 0.0);
        assert!(border_curtain_alpha(52.0, 0.0, true, 1.0) > 0.20);
        assert!(
            border_curtain_alpha(52.0, 1.0, true, 1.0)
                < border_curtain_alpha(52.0, 0.0, true, 1.0)
        );
        assert_eq!(border_curtain_alpha(52.0, 0.0, true, 0.0), 0.0);

        // Outside standing at (0, 68, 0) with corrupted hills due South (+Z, yaw=0) activates look haze,
        // while turning North (-Z, yaw=180) drops look haze down to 0.
        let mut atmo = ClientAtmosphere {
            in_overworld: true,
            camera_y: 68.0,
            height_above_ground: 2.0,
            border_veils: vec![
                BorderHazeCell {
                    x: 0.0,
                    ground_y: 66.0,
                    z: 44.0,
                    rgb: [0.28, 0.06, 0.05],
                    is_edge: true,
                    density: 1.0,
                },
                BorderHazeCell {
                    x: 12.0,
                    ground_y: 66.0,
                    z: 58.0,
                    rgb: [0.28, 0.06, 0.05],
                    is_edge: false,
                    density: 1.0,
                },
            ],
            ..ClientAtmosphere::default()
        };
        for _ in 0..80 {
            update_directional_look_haze(&mut atmo, [0.0, 68.0, 0.0], 0.0);
        }
        assert!(
            atmo.look_corrupt_factor > 0.45,
            "looking directly into hell from outside should engage haze, got {}",
            atmo.look_corrupt_factor
        );

        let (ext_s, ext_e, _, _, ext_sky, _) =
            compute_fog_targets(baseline, 0.0, 68.0, 0.0, atmo.look_corrupt_factor);
        assert!(ext_s == baseline.0 && ext_e < baseline.1 && ext_sky < baseline.4);

        for _ in 0..120 {
            update_directional_look_haze(&mut atmo, [0.0, 68.0, 0.0], 180.0);
        }
        assert!(
            atmo.look_corrupt_factor < 0.02,
            "looking away into clean Overworld should clear external look haze, got {}",
            atmo.look_corrupt_factor
        );
    }
}
