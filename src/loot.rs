use crate::state::RiftState;
use crate::types::{NETHER, OVERWORLD, OutpostKind, spatial_hash, strip_ns};
use mod_api::{ContainerLootFilledEvent, ItemKey, ItemStack, Registrar};

/// Pre-registered item keys cached during `Hooks::register` so `container_loot_filled`
/// can enrich Fortress and Outpost chests using read-only `LevelHost`.
#[derive(Clone, Copy)]
pub struct ItemPalette {
    pub netherite_ingot: ItemKey,
    pub netherite_scrap: ItemKey,
    pub ancient_debris: ItemKey,
    pub upgrade_template: ItemKey,
    pub diamond: ItemKey,
    pub diamond_block: ItemKey,
    pub gold_block: ItemKey,
    pub gold_ingot: ItemKey,
    pub iron_block: ItemKey,
    pub iron_ingot: ItemKey,
    pub raw_iron: ItemKey,
    pub raw_gold: ItemKey,
    pub coal: ItemKey,
    pub coal_block: ItemKey,
    pub enchanted_golden_apple: ItemKey,
    pub golden_apple: ItemKey,
    pub golden_carrot: ItemKey,
    pub cooked_porkchop: ItemKey,
    pub porkchop: ItemKey,
    pub wheat: ItemKey,
    pub wheat_seeds: ItemKey,
    pub bread: ItemKey,
    pub carrot: ItemKey,
    pub potato: ItemKey,
    pub leather: ItemKey,
    pub bone: ItemKey,
    pub saddle: ItemKey,
    pub lead: ItemKey,
    pub name_tag: ItemKey,
    pub iron_sword: ItemKey,
    pub iron_axe: ItemKey,
    pub golden_axe: ItemKey,
    pub diamond_sword: ItemKey,
    pub iron_pickaxe: ItemKey,
    pub golden_pickaxe: ItemKey,
    pub flint_and_steel: ItemKey,
    pub tnt: ItemKey,
    pub emerald: ItemKey,
    pub nether_wart: ItemKey,
    pub crossbow: ItemKey,
    pub arrow: ItemKey,
    pub shield: ItemKey,
    pub iron_chestplate: ItemKey,
    pub golden_chestplate: ItemKey,
    pub blaze_rod: ItemKey,
    pub magma_cream: ItemKey,
    pub ender_pearl: ItemKey,
    pub spectral_arrow: ItemKey,
    pub fire_charge: ItemKey,
    pub ghast_tear: ItemKey,
    pub obsidian: ItemKey,
    pub crying_obsidian: ItemKey,
    pub experience_bottle: ItemKey,
    pub totem_of_undying: ItemKey,
}

impl ItemPalette {
    pub fn register(r: &mut dyn Registrar) -> Self {
        Self {
            netherite_ingot: r.item_key("minecraft:netherite_ingot"),
            netherite_scrap: r.item_key("minecraft:netherite_scrap"),
            ancient_debris: r.item_key("minecraft:ancient_debris"),
            upgrade_template: r.item_key("minecraft:netherite_upgrade_smithing_template"),
            diamond: r.item_key("minecraft:diamond"),
            diamond_block: r.item_key("minecraft:diamond_block"),
            gold_block: r.item_key("minecraft:gold_block"),
            gold_ingot: r.item_key("minecraft:gold_ingot"),
            iron_block: r.item_key("minecraft:iron_block"),
            iron_ingot: r.item_key("minecraft:iron_ingot"),
            raw_iron: r.item_key("minecraft:raw_iron"),
            raw_gold: r.item_key("minecraft:raw_gold"),
            coal: r.item_key("minecraft:coal"),
            coal_block: r.item_key("minecraft:coal_block"),
            enchanted_golden_apple: r.item_key("minecraft:enchanted_golden_apple"),
            golden_apple: r.item_key("minecraft:golden_apple"),
            golden_carrot: r.item_key("minecraft:golden_carrot"),
            cooked_porkchop: r.item_key("minecraft:cooked_porkchop"),
            porkchop: r.item_key("minecraft:porkchop"),
            wheat: r.item_key("minecraft:wheat"),
            wheat_seeds: r.item_key("minecraft:wheat_seeds"),
            bread: r.item_key("minecraft:bread"),
            carrot: r.item_key("minecraft:carrot"),
            potato: r.item_key("minecraft:potato"),
            leather: r.item_key("minecraft:leather"),
            bone: r.item_key("minecraft:bone"),
            saddle: r.item_key("minecraft:saddle"),
            lead: r.item_key("minecraft:lead"),
            name_tag: r.item_key("minecraft:name_tag"),
            iron_sword: r.item_key("minecraft:iron_sword"),
            iron_axe: r.item_key("minecraft:iron_axe"),
            golden_axe: r.item_key("minecraft:golden_axe"),
            diamond_sword: r.item_key("minecraft:diamond_sword"),
            iron_pickaxe: r.item_key("minecraft:iron_pickaxe"),
            golden_pickaxe: r.item_key("minecraft:golden_pickaxe"),
            flint_and_steel: r.item_key("minecraft:flint_and_steel"),
            tnt: r.item_key("minecraft:tnt"),
            emerald: r.item_key("minecraft:emerald"),
            nether_wart: r.item_key("minecraft:nether_wart"),
            crossbow: r.item_key("minecraft:crossbow"),
            arrow: r.item_key("minecraft:arrow"),
            shield: r.item_key("minecraft:shield"),
            iron_chestplate: r.item_key("minecraft:iron_chestplate"),
            golden_chestplate: r.item_key("minecraft:golden_chestplate"),
            blaze_rod: r.item_key("minecraft:blaze_rod"),
            magma_cream: r.item_key("minecraft:magma_cream"),
            ender_pearl: r.item_key("minecraft:ender_pearl"),
            spectral_arrow: r.item_key("minecraft:spectral_arrow"),
            fire_charge: r.item_key("minecraft:fire_charge"),
            ghast_tear: r.item_key("minecraft:ghast_tear"),
            obsidian: r.item_key("minecraft:obsidian"),
            crying_obsidian: r.item_key("minecraft:crying_obsidian"),
            experience_bottle: r.item_key("minecraft:experience_bottle"),
            totem_of_undying: r.item_key("minecraft:totem_of_undying"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChestLootTier {
    CitadelVault,
    CitadelArmory,
    CitadelReserve,
    OutpostVault(OutpostKind),
    OutpostSupply(OutpostKind),
    NetherFobVault,
    NetherFobSupply,
}

#[cfg(test)]
pub fn classify_structure_chest(state: &RiftState, pos: [i32; 3]) -> Option<ChestLootTier> {
    classify_structure_chest_in_dim(state, OVERWORLD, pos)
}

pub fn classify_structure_chest_in_dim(
    state: &RiftState,
    dimension: &str,
    pos: [i32; 3],
) -> Option<ChestLootTier> {
    if dimension == NETHER {
        for f in &state.nether_fobs {
            let dx_abs = (pos[0] - f[0]).abs();
            let dz = pos[2] - f[2];
            let cheb = dx_abs.max(dz.abs());
            let dy = (pos[1] - f[1]).abs();
            if cheb <= 26 && dy <= 24 {
                let is_vault = (12..=18).contains(&dx_abs) && (-8..=-4).contains(&dz);
                return Some(if is_vault {
                    ChestLootTier::NetherFobVault
                } else {
                    ChestLootTier::NetherFobSupply
                });
            }
        }
        return None;
    }

    if dimension != OVERWORLD {
        return None;
    }

    for c in &state.citadels {
        let dx = (pos[0] - c[0]).abs();
        let dz = (pos[2] - c[2]).abs();
        let cheb = dx.max(dz);
        if cheb <= 30 && (pos[1] - c[1]).abs() <= 28 {
            return Some(if dx >= 14 && dz >= 14 {
                if (pos[0] - c[0]) * (pos[2] - c[2]) > 0 {
                    ChestLootTier::CitadelVault
                } else {
                    ChestLootTier::CitadelArmory
                }
            } else {
                ChestLootTier::CitadelReserve
            });
        }
    }

    for o in &state.outposts {
        let dx_abs = (pos[0] - o.center[0]).abs();
        let dz_abs = (pos[2] - o.center[2]).abs();
        let cheb = dx_abs.max(dz_abs);
        let dy = pos[1] - o.center[1];
        if cheb <= 30 && dy.abs() <= 32 {
            for (off, expect_vault, _, _) in crate::outposts::outpost_chest_specs(o.kind) {
                if pos == [o.center[0] + off[0], o.center[1] + off[1], o.center[2] + off[2]] {
                    return Some(if *expect_vault {
                        ChestLootTier::OutpostVault(o.kind)
                    } else {
                        ChestLootTier::OutpostSupply(o.kind)
                    });
                }
            }
            let is_vault = dy >= 7;
            return Some(if is_vault {
                ChestLootTier::OutpostVault(o.kind)
            } else {
                ChestLootTier::OutpostSupply(o.kind)
            });
        }
    }

    None
}

fn push_stack(drops: &mut Vec<ItemStack>, key: ItemKey, count: u32) {
    if drops.len() >= 25 {
        return;
    }
    if let Some(stack) = ItemStack::new(key, count) {
        drops.push(stack);
    }
}

pub fn enrich_container_loot(
    state: &RiftState,
    event: &mut ContainerLootFilledEvent<'_>,
    items: &ItemPalette,
) {
    let Some(pos) = event.context.block else {
        return;
    };
    let Some(tier) = classify_structure_chest_in_dim(state, event.context.dimension, pos) else {
        return;
    };

    let h = spatial_hash(pos[0], pos[1], pos[2], state.seed ^ 0x1007_C4E5);
    let r = |shift: u32, min: u32, max: u32| -> u32 {
        min + (((h >> shift) as u32) % (max - min + 1))
    };

    match tier {
        ChestLootTier::CitadelVault => {
            push_stack(event.drops, items.netherite_ingot, r(0, 1, 2));
            push_stack(event.drops, items.ancient_debris, r(4, 2, 4));
            push_stack(event.drops, items.upgrade_template, 1);
            push_stack(event.drops, items.diamond, r(8, 5, 9));
            push_stack(event.drops, items.gold_block, r(12, 2, 3));
            push_stack(
                event.drops,
                if h % 3 == 0 {
                    items.enchanted_golden_apple
                } else {
                    items.golden_apple
                },
                if h % 3 == 0 { 1 } else { r(16, 2, 4) },
            );
            push_stack(event.drops, items.experience_bottle, r(20, 8, 16));
            if h % 2 == 0 {
                push_stack(event.drops, items.totem_of_undying, 1);
            }
        }
        ChestLootTier::CitadelArmory => {
            push_stack(event.drops, items.netherite_scrap, r(0, 2, 4));
            push_stack(event.drops, items.diamond, r(4, 3, 6));
            push_stack(event.drops, items.golden_apple, r(8, 2, 4));
            push_stack(event.drops, items.blaze_rod, r(12, 4, 8));
            push_stack(event.drops, items.spectral_arrow, r(16, 16, 28));
            push_stack(event.drops, items.ender_pearl, r(20, 4, 8));
            push_stack(event.drops, items.ghast_tear, r(24, 2, 4));
        }
        ChestLootTier::CitadelReserve => {
            push_stack(event.drops, items.gold_ingot, r(0, 6, 14));
            push_stack(event.drops, items.golden_carrot, r(4, 8, 16));
            push_stack(event.drops, items.cooked_porkchop, r(8, 8, 16));
            push_stack(event.drops, items.fire_charge, r(12, 6, 12));
            push_stack(event.drops, items.crying_obsidian, r(16, 4, 8));
            push_stack(event.drops, items.blaze_rod, r(20, 2, 5));
        }
        ChestLootTier::OutpostVault(OutpostKind::HoglinVillage) => {
            // Farmstead Hayloft / Smokehouse Reserve: generous food & modest stolen metal, no high-end vault gear.
            event.drops.clear();
            push_stack(event.drops, items.cooked_porkchop, r(0, 14, 24));
            push_stack(event.drops, items.golden_carrot, r(4, 6, 12));
            push_stack(event.drops, items.bread, r(8, 8, 16));
            push_stack(event.drops, items.iron_ingot, r(12, 4, 8));
            push_stack(event.drops, items.gold_ingot, r(16, 4, 8));
            push_stack(event.drops, items.leather, r(20, 8, 14));
            push_stack(
                event.drops,
                if h % 2 == 0 { items.saddle } else { items.name_tag },
                1,
            );
        }
        ChestLootTier::OutpostSupply(OutpostKind::HoglinVillage) => {
            // Hoglin pens & crop sheds: raw pork, wheat, seeds, carrots, potatoes, bones & leads.
            event.drops.clear();
            push_stack(event.drops, items.porkchop, r(0, 12, 22));
            push_stack(event.drops, items.cooked_porkchop, r(4, 6, 12));
            push_stack(event.drops, items.wheat, r(8, 14, 24));
            push_stack(event.drops, items.wheat_seeds, r(12, 10, 20));
            push_stack(event.drops, items.carrot, r(16, 8, 16));
            push_stack(event.drops, items.potato, r(20, 6, 14));
            push_stack(event.drops, items.leather, r(24, 6, 12));
            push_stack(event.drops, items.bone, r(28, 6, 12));
            if h % 3 == 0 {
                push_stack(event.drops, items.lead, r(32, 1, 2));
            }
        }
        ChestLootTier::OutpostVault(OutpostKind::InfernalFoundry) => {
            // Slag-Forge Foreman Vault: strong smelting treasure, smithing gear, and scrap/debris.
            event.drops.clear();
            push_stack(event.drops, items.netherite_scrap, r(0, 2, 4));
            push_stack(event.drops, items.ancient_debris, r(4, 1, 2));
            if h % 2 == 0 {
                push_stack(event.drops, items.upgrade_template, 1);
            }
            push_stack(event.drops, items.iron_block, r(8, 2, 5));
            push_stack(event.drops, items.gold_block, r(12, 1, 3));
            push_stack(event.drops, items.diamond, r(16, 4, 8));
            push_stack(
                event.drops,
                if h % 3 == 0 { items.diamond_sword } else { items.iron_axe },
                1,
            );
            push_stack(event.drops, items.golden_apple, r(20, 1, 2));
        }
        ChestLootTier::OutpostSupply(OutpostKind::InfernalFoundry) => {
            event.drops.clear();
            push_stack(event.drops, items.raw_iron, r(0, 12, 22));
            push_stack(event.drops, items.raw_gold, r(4, 6, 14));
            push_stack(event.drops, items.iron_ingot, r(8, 12, 24));
            push_stack(event.drops, items.coal_block, r(12, 3, 6));
            push_stack(event.drops, items.blaze_rod, r(16, 4, 9));
            push_stack(event.drops, items.magma_cream, r(20, 4, 8));
            push_stack(event.drops, items.obsidian, r(24, 6, 12));
        }
        ChestLootTier::OutpostVault(OutpostKind::SiegeWatchtower) => {
            // Warband Barracks Keep Vault: solid frontline weapons, armor & munitions, modest valuables.
            event.drops.clear();
            push_stack(
                event.drops,
                if h % 2 == 0 { items.iron_sword } else { items.crossbow },
                1,
            );
            push_stack(
                event.drops,
                if h % 2 == 0 {
                    items.iron_chestplate
                } else {
                    items.golden_chestplate
                },
                1,
            );
            push_stack(event.drops, items.shield, 1);
            push_stack(event.drops, items.spectral_arrow, r(0, 16, 28));
            push_stack(event.drops, items.golden_apple, r(4, 1, 2));
            push_stack(event.drops, items.iron_ingot, r(8, 8, 14));
            push_stack(event.drops, items.gold_ingot, r(12, 6, 12));
            push_stack(event.drops, items.experience_bottle, r(16, 6, 12));
        }
        ChestLootTier::OutpostSupply(OutpostKind::SiegeWatchtower) => {
            // Barracks Mess & Bunk Footlockers: rations, arrows, leather & iron scraps.
            event.drops.clear();
            push_stack(event.drops, items.cooked_porkchop, r(0, 6, 12));
            push_stack(event.drops, items.bread, r(4, 6, 12));
            push_stack(event.drops, items.arrow, r(8, 16, 28));
            push_stack(event.drops, items.iron_ingot, r(12, 4, 9));
            push_stack(event.drops, items.gold_ingot, r(16, 4, 8));
            push_stack(event.drops, items.coal, r(20, 8, 16));
            push_stack(event.drops, items.leather, r(24, 4, 8));
        }
        ChestLootTier::OutpostVault(OutpostKind::BoneCatacomb) => {
            event.drops.clear();
            push_stack(event.drops, items.ancient_debris, r(0, 1, 2));
            push_stack(event.drops, items.diamond, r(4, 3, 6));
            push_stack(event.drops, items.ghast_tear, r(8, 2, 5));
            push_stack(event.drops, items.crying_obsidian, r(12, 4, 8));
            push_stack(event.drops, items.bone, r(16, 12, 24));
            push_stack(event.drops, items.experience_bottle, r(20, 8, 16));
            if h % 3 == 0 {
                push_stack(event.drops, items.totem_of_undying, 1);
            }
        }
        ChestLootTier::OutpostSupply(OutpostKind::BoneCatacomb) => {
            event.drops.clear();
            push_stack(event.drops, items.bone, r(0, 12, 22));
            push_stack(event.drops, items.coal, r(4, 8, 16));
            push_stack(event.drops, items.crying_obsidian, r(8, 2, 5));
            push_stack(event.drops, items.blaze_rod, r(12, 3, 7));
            push_stack(event.drops, items.spectral_arrow, r(16, 12, 22));
            push_stack(event.drops, items.experience_bottle, r(20, 5, 10));
        }
        ChestLootTier::OutpostVault(OutpostKind::ArenaPit) => {
            // Fighting Pit Grandstand Vault: champion gladiator prizes and combat gear.
            event.drops.clear();
            push_stack(event.drops, items.diamond_block, 1);
            push_stack(event.drops, items.diamond, r(0, 4, 7));
            push_stack(event.drops, items.netherite_scrap, r(4, 2, 4));
            push_stack(event.drops, items.gold_block, r(8, 2, 3));
            push_stack(event.drops, items.golden_apple, r(12, 2, 4));
            if h % 2 == 0 {
                push_stack(event.drops, items.diamond_sword, 1);
            }
            push_stack(event.drops, items.experience_bottle, r(16, 10, 18));
        }
        ChestLootTier::OutpostSupply(OutpostKind::ArenaPit) => {
            event.drops.clear();
            push_stack(event.drops, items.cooked_porkchop, r(0, 10, 18));
            push_stack(event.drops, items.golden_carrot, r(4, 6, 12));
            push_stack(event.drops, items.iron_ingot, r(8, 8, 16));
            push_stack(event.drops, items.gold_ingot, r(12, 8, 16));
            push_stack(event.drops, items.spectral_arrow, r(16, 16, 28));
            push_stack(
                event.drops,
                if h % 2 == 0 { items.golden_axe } else { items.iron_sword },
                1,
            );
            if h % 2 == 1 {
                push_stack(event.drops, items.shield, 1);
            }
        }
        ChestLootTier::OutpostVault(OutpostKind::AlchemistSpire) => {
            // Plundered War-Treasury High Vault: top-tier Piglin hoard treasure!
            event.drops.clear();
            push_stack(event.drops, items.netherite_ingot, r(0, 1, 2));
            push_stack(event.drops, items.ancient_debris, r(4, 3, 5));
            push_stack(event.drops, items.upgrade_template, 1);
            push_stack(event.drops, items.diamond_block, r(8, 1, 2));
            push_stack(event.drops, items.gold_block, r(12, 3, 5));
            push_stack(
                event.drops,
                if h % 2 == 0 {
                    items.enchanted_golden_apple
                } else {
                    items.golden_apple
                },
                if h % 2 == 0 { 1 } else { r(16, 3, 5) },
            );
            if h % 2 == 0 {
                push_stack(event.drops, items.totem_of_undying, 1);
            }
            push_stack(event.drops, items.experience_bottle, r(20, 14, 24));
        }
        ChestLootTier::OutpostSupply(OutpostKind::AlchemistSpire) => {
            // Treasury Courtyard Crate Yards: rich plundered metals & gems.
            event.drops.clear();
            push_stack(event.drops, items.gold_ingot, r(0, 14, 24));
            push_stack(event.drops, items.iron_block, r(4, 2, 4));
            push_stack(event.drops, items.raw_gold, r(8, 10, 18));
            push_stack(event.drops, items.diamond, r(12, 3, 6));
            push_stack(event.drops, items.netherite_scrap, r(16, 2, 3));
            push_stack(event.drops, items.golden_apple, r(20, 1, 3));
            push_stack(event.drops, items.ender_pearl, r(24, 4, 8));
            push_stack(event.drops, items.obsidian, r(28, 6, 12));
        }
        ChestLootTier::OutpostVault(OutpostKind::HoglinMineshaft) => {
            // Underground Hoglin Strip-Mine Sorting & Deep Vein Vaults.
            event.drops.clear();
            push_stack(
                event.drops,
                if h % 2 == 0 {
                    items.iron_pickaxe
                } else {
                    items.golden_pickaxe
                },
                1,
            );
            push_stack(event.drops, items.raw_gold, r(0, 12, 22));
            push_stack(event.drops, items.raw_iron, r(4, 14, 24));
            push_stack(event.drops, items.diamond, r(8, 3, 6));
            if h % 2 == 0 {
                push_stack(event.drops, items.ancient_debris, r(12, 1, 2));
            }
            push_stack(event.drops, items.netherite_scrap, r(16, 1, 3));
            push_stack(event.drops, items.emerald, r(20, 4, 8));
            push_stack(event.drops, items.tnt, r(24, 3, 6));
        }
        ChestLootTier::OutpostSupply(OutpostKind::HoglinMineshaft) => {
            event.drops.clear();
            push_stack(event.drops, items.raw_iron, r(0, 10, 20));
            push_stack(event.drops, items.raw_gold, r(4, 6, 14));
            push_stack(event.drops, items.coal, r(8, 14, 26));
            push_stack(event.drops, items.iron_ingot, r(12, 5, 11));
            push_stack(event.drops, items.tnt, r(16, 2, 4));
            push_stack(event.drops, items.cooked_porkchop, r(20, 6, 12));
        }
        ChestLootTier::OutpostVault(OutpostKind::SunkenBurrowVault) => {
            // Subterranean Sow Nest Hoard: buried gold, emeralds, diamonds & choice feed.
            event.drops.clear();
            push_stack(event.drops, items.gold_block, r(0, 1, 2));
            push_stack(event.drops, items.emerald, r(4, 5, 10));
            push_stack(event.drops, items.diamond, r(8, 2, 4));
            push_stack(event.drops, items.golden_carrot, r(12, 10, 18));
            push_stack(event.drops, items.golden_apple, r(16, 1, 2));
            push_stack(event.drops, items.cooked_porkchop, r(20, 14, 22));
            push_stack(event.drops, items.saddle, 1);
        }
        ChestLootTier::OutpostSupply(OutpostKind::SunkenBurrowVault) => {
            event.drops.clear();
            push_stack(event.drops, items.porkchop, r(0, 10, 18));
            push_stack(event.drops, items.cooked_porkchop, r(4, 8, 14));
            push_stack(event.drops, items.nether_wart, r(8, 8, 16));
            push_stack(event.drops, items.carrot, r(12, 8, 16));
            push_stack(event.drops, items.bone, r(16, 8, 16));
            push_stack(event.drops, items.leather, r(20, 6, 12));
        }
        ChestLootTier::OutpostVault(OutpostKind::SubterraneanMagmaCistern) => {
            // Deep Geothermal Siphon Engine Vault: rich deep-strata smelting treasure.
            event.drops.clear();
            push_stack(event.drops, items.netherite_scrap, r(0, 2, 4));
            push_stack(event.drops, items.ancient_debris, r(4, 1, 2));
            push_stack(event.drops, items.diamond, r(8, 4, 7));
            push_stack(event.drops, items.iron_block, r(12, 2, 4));
            push_stack(event.drops, items.gold_block, r(16, 1, 2));
            push_stack(event.drops, items.blaze_rod, r(20, 6, 10));
            push_stack(event.drops, items.golden_apple, r(24, 1, 3));
        }
        ChestLootTier::OutpostSupply(OutpostKind::SubterraneanMagmaCistern) => {
            event.drops.clear();
            push_stack(event.drops, items.blaze_rod, r(0, 4, 9));
            push_stack(event.drops, items.magma_cream, r(4, 5, 10));
            push_stack(event.drops, items.obsidian, r(8, 6, 14));
            push_stack(event.drops, items.fire_charge, r(12, 6, 12));
            push_stack(event.drops, items.coal_block, r(16, 2, 4));
            push_stack(event.drops, items.raw_iron, r(20, 8, 16));
        }
        ChestLootTier::OutpostVault(OutpostKind::PlunderCaravan) => {
            // Plunder Wagon Strongbox: stolen village coin, weapons & traveling loot.
            event.drops.clear();
            push_stack(event.drops, items.gold_ingot, r(0, 10, 18));
            push_stack(event.drops, items.iron_block, r(4, 1, 2));
            push_stack(event.drops, items.emerald, r(8, 5, 10));
            push_stack(
                event.drops,
                if h % 2 == 0 {
                    items.crossbow
                } else {
                    items.iron_sword
                },
                1,
            );
            push_stack(event.drops, items.diamond, r(12, 2, 4));
            push_stack(event.drops, items.golden_apple, r(16, 1, 2));
            push_stack(event.drops, items.saddle, 1);
        }
        ChestLootTier::OutpostSupply(OutpostKind::PlunderCaravan) => {
            event.drops.clear();
            push_stack(event.drops, items.bread, r(0, 8, 14));
            push_stack(event.drops, items.wheat, r(4, 10, 18));
            push_stack(event.drops, items.cooked_porkchop, r(8, 8, 14));
            push_stack(event.drops, items.leather, r(12, 6, 12));
            push_stack(event.drops, items.iron_ingot, r(16, 5, 10));
            push_stack(event.drops, items.arrow, r(20, 14, 24));
            push_stack(event.drops, items.emerald, r(24, 2, 5));
        }
        ChestLootTier::OutpostVault(OutpostKind::SteppedNetherZiggurat) => {
            // High-Value Tusk-Horned Ziggurat Sanctum Vault.
            event.drops.clear();
            push_stack(event.drops, items.netherite_scrap, r(0, 3, 5));
            push_stack(event.drops, items.ancient_debris, r(4, 2, 4));
            push_stack(event.drops, items.diamond_block, 1);
            push_stack(event.drops, items.gold_block, r(8, 2, 4));
            push_stack(
                event.drops,
                if h % 3 == 0 {
                    items.enchanted_golden_apple
                } else {
                    items.golden_apple
                },
                if h % 3 == 0 { 1 } else { r(12, 2, 4) },
            );
            if h % 2 == 0 {
                push_stack(event.drops, items.totem_of_undying, 1);
            }
            push_stack(event.drops, items.experience_bottle, r(16, 12, 20));
        }
        ChestLootTier::OutpostSupply(OutpostKind::SteppedNetherZiggurat) => {
            event.drops.clear();
            push_stack(event.drops, items.gold_ingot, r(0, 12, 20));
            push_stack(event.drops, items.crying_obsidian, r(4, 4, 8));
            push_stack(event.drops, items.bone, r(8, 10, 18));
            push_stack(event.drops, items.spectral_arrow, r(12, 16, 28));
            push_stack(event.drops, items.diamond, r(16, 2, 5));
            push_stack(event.drops, items.experience_bottle, r(20, 8, 14));
        }
        ChestLootTier::OutpostVault(OutpostKind::TuskSiegeDam) => {
            // Siege Engineer Safe: heavy explosives, iron & combat hardware.
            event.drops.clear();
            push_stack(event.drops, items.iron_block, r(0, 2, 3));
            push_stack(event.drops, items.tnt, r(4, 4, 8));
            push_stack(event.drops, items.crossbow, 1);
            push_stack(event.drops, items.iron_axe, 1);
            push_stack(event.drops, items.netherite_scrap, r(8, 1, 3));
            push_stack(event.drops, items.diamond, r(12, 3, 6));
            push_stack(event.drops, items.golden_apple, r(16, 1, 2));
            push_stack(event.drops, items.spectral_arrow, r(20, 16, 24));
        }
        ChestLootTier::OutpostSupply(OutpostKind::TuskSiegeDam) => {
            event.drops.clear();
            push_stack(event.drops, items.tnt, r(0, 2, 5));
            push_stack(event.drops, items.flint_and_steel, 1);
            push_stack(event.drops, items.coal, r(4, 10, 18));
            push_stack(event.drops, items.iron_ingot, r(8, 8, 16));
            push_stack(event.drops, items.fire_charge, r(12, 6, 12));
            push_stack(event.drops, items.arrow, r(16, 16, 28));
        }
        ChestLootTier::NetherFobVault => {
            push_stack(event.drops, items.netherite_ingot, 1);
            push_stack(event.drops, items.ancient_debris, r(0, 2, 4));
            push_stack(event.drops, items.upgrade_template, 1);
            push_stack(event.drops, items.diamond_block, 1);
            push_stack(event.drops, items.gold_block, r(4, 2, 4));
            push_stack(
                event.drops,
                if h % 3 == 0 {
                    items.enchanted_golden_apple
                } else {
                    items.golden_apple
                },
                if h % 3 == 0 { 1 } else { r(8, 2, 4) },
            );
            push_stack(event.drops, items.experience_bottle, r(12, 10, 18));
        }
        ChestLootTier::NetherFobSupply => {
            push_stack(event.drops, items.netherite_scrap, r(0, 1, 3));
            push_stack(event.drops, items.gold_ingot, r(4, 10, 18));
            push_stack(event.drops, items.iron_ingot, r(8, 10, 20));
            push_stack(event.drops, items.blaze_rod, r(12, 4, 8));
            push_stack(event.drops, items.golden_carrot, r(16, 8, 16));
            push_stack(event.drops, items.obsidian, r(20, 6, 12));
        }
    }

    // Never keep vanilla empty junk if somehow rolled in non-treasure containers.
    let _ = strip_ns(event.context.table);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{NetherFlavor, OutpostSite};

    #[test]
    fn classifies_citadel_and_outpost_chest_tiers_accurately() {
        let mut st = RiftState::new();
        st.citadels.push([100, 64, 100]);
        st.outposts.push(OutpostSite {
            center: [260, 70, 100],
            kind: OutpostKind::HoglinVillage,
            flavor: NetherFlavor::CrimsonForest,
        });

        assert_eq!(
            classify_structure_chest(&st, [84, 65, 83]),
            Some(ChestLootTier::CitadelVault)
        );
        assert_eq!(
            classify_structure_chest(&st, [117, 65, 83]),
            Some(ChestLootTier::CitadelArmory)
        );
        assert_eq!(
            classify_structure_chest(&st, [106, 65, 119]),
            Some(ChestLootTier::CitadelReserve)
        );
        assert_eq!(
            classify_structure_chest(&st, [242, 79, 81]),
            Some(ChestLootTier::OutpostVault(OutpostKind::HoglinVillage))
        );
        assert_eq!(
            classify_structure_chest(&st, [275, 79, 86]),
            Some(ChestLootTier::OutpostSupply(OutpostKind::HoglinVillage))
        );
        assert_eq!(classify_structure_chest(&st, [0, 64, 0]), None);

        // Verify every chest placed across all 12 OutpostKind archetypes resolves cleanly.
        for (i, kind) in OutpostKind::ALL.into_iter().enumerate() {
            let center = [600 + (i as i32) * 120, 70, 600];
            let mut single = RiftState::new();
            single.outposts.push(OutpostSite {
                center,
                kind,
                flavor: NetherFlavor::CrimsonForest,
            });
            for (off, expect_vault, _, _) in crate::outposts::outpost_chest_specs(kind) {
                let p = [center[0] + off[0], center[1] + off[1], center[2] + off[2]];
                let expected = if *expect_vault {
                    ChestLootTier::OutpostVault(kind)
                } else {
                    ChestLootTier::OutpostSupply(kind)
                };
                assert_eq!(
                    classify_structure_chest(&single, p),
                    Some(expected),
                    "{kind:?} chest offset {off:?} misclassified"
                );
            }
        }

        // Verify Nether Forward Operating Base chests resolve exclusively inside NETHER.
        let mut fob_state = RiftState::new();
        fob_state.nether_fobs.push([100, 52, -100]);
        for (off, expect_vault, _, _) in crate::nether_fob::fob_chest_specs() {
            let p = [100 + off[0], 52 + off[1], -100 + off[2]];
            let expected = if *expect_vault {
                ChestLootTier::NetherFobVault
            } else {
                ChestLootTier::NetherFobSupply
            };
            assert_eq!(classify_structure_chest_in_dim(&fob_state, NETHER, p), Some(expected));
            assert_eq!(classify_structure_chest(&fob_state, p), None);
        }
    }
}
