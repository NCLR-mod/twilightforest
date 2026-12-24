//! The uncrafting table and drying rack menus, plus drying-rack persistence.
//!
//! Java gives both blocks a `BlockEntity` and a `Menu` with a slot view. The
//! engine's content API has no custom block entity, so the port uses a
//! blockless mod menu (`open_menu` with icons) plus a `screen_render_post`
//! overlay, the same pattern as ProjectE's transmutation table. Drying timers
//! are saved in `tf_drying_v1.txt` so a reload or a chunk unload does not lose
//! what is on a rack.

use mod_api::{
    ClientHost, ConfigPath, DrawContext, Host, InteractionResult, ItemStack, MenuClickedEvent,
    MenuReplace, PlayerRef, ScreenRenderPostEvent, ScreenView, ServerHost, Text,
    UseItemOnEvent, UseWithoutItemEvent, text::TextContent,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const UI_MARK: &str = "解构台 | ";
const DRYING_MARK: &str = "晾晒架 | ";
const DRYING_FILE: &str = "tf_drying_v1.txt";

/// Container slots of the uncrafting menu (5 rows = 45 slots).
const UC_INPUT: usize = 0;
const UC_OUTPUTS: usize = 10;
const UC_OUTPUT_COUNT: usize = 10;
const UC_CRUMBLE: usize = 40;
const UC_CLEAR: usize = 41;
const UC_ROWS: u8 = 5;

/// Container slots of the drying menu (3 rows = 27 slots).
const DRY_ITEM: usize = 0;
const DRY_TAKE: usize = 10;
const DRY_ROWS: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Uncrafting,
    Drying,
}

#[derive(Clone)]
struct View {
    kind: Kind,
    window: i32,
    pos: [i32; 3],
    /// `(inventory slot, item id)` selected for uncrafting.
    selected: Option<(u32, String)>,
    ingredients: Vec<(String, u32)>,
    notice: String,
}

static VIEWS: OnceLock<Mutex<HashMap<u128, View>>> = OnceLock::new();
fn views() -> &'static Mutex<HashMap<u128, View>> {
    VIEWS.get_or_init(Default::default)
}

fn header(s: &str) -> Option<(Kind, String)> {
    if let Some(rest) = s.strip_prefix(UI_MARK) {
        return Some((Kind::Uncrafting, rest.to_owned()));
    }
    s.strip_prefix(DRYING_MARK).map(|rest| (Kind::Drying, rest.to_owned()))
}

fn ours(screen: &ScreenView<'_>) -> Option<(Kind, String)> {
    if screen.id != "inventory" {
        return None;
    }
    match &screen.title?.content {
        TextContent::Literal(s) => header(s),
        _ => None,
    }
}

fn make_stack(host: &dyn Host, id: &str, count: u32) -> Option<ItemStack> {
    ItemStack::new(host.item_key(&mod_api::Identifier::parse(id).ok()?)?, count)
}

fn icon_or(host: &dyn Host, id: &str) -> Option<ItemStack> {
    make_stack(host, id, 1).or_else(|| make_stack(host, "minecraft:stone", 1))
}

/// The ingredients a crafted item takes apart into, from the carried recipes.
fn ingredients(host: &dyn Host, id: &str) -> Vec<(String, u32)> {
    let Some((_, list)) = crate::uncraft_data::RECIPES.iter().find(|(out, _)| *out == id) else {
        return Vec::new();
    };
    list.iter()
        .map(|(item, count)| {
            if let Some(tag) = item.strip_prefix('#') {
                resolve_tag(host, tag).unwrap_or_else(|| (item.to_string(), *count))
            } else {
                ((*item).to_string(), *count)
            }
        })
        .collect()
}

/// A tag ingredient resolved to one concrete item the player can be given.
fn resolve_tag(host: &dyn Host, tag: &str) -> Option<(String, u32)> {
    let full = if tag.contains(':') { tag.to_owned() } else { format!("c:{tag}") };
    let candidates = [
        "minecraft:iron_ingot", "minecraft:gold_ingot", "minecraft:diamond", "minecraft:stick",
        "minecraft:planks", "minecraft:paper", "minecraft:stone", "minecraft:cobblestone",
        "minecraft:wooden_slab", "minecraft:coal", "minecraft:redstone", "minecraft:glass",
        "twilightforest:canopy_planks", "twilightforest:ironwood_ingot", "twilightforest:steeleaf_ingot",
        "twilightforest:knightmetal_ingot", "twilightforest:fiery_ingot", "twilightforest:livestock_meal",
        "twilightforest:torchberries", "twilightforest:underbrick", "twilightforest:mazestone",
        "twilightforest:nagastone", "twilightforest:castle_brick", "twilightforest:aurora_brick",
    ];
    for id in candidates {
        let entry = host.registry_entry("minecraft:item", id)?;
        if host.registry_entry_in_tag(&entry, &full) == Some(true) {
            let count = crate::uncraft_data::RECIPES
                .iter()
                .flat_map(|(_, list)| list.iter())
                .find(|(ing, _)| ing == &format!("#{full}"))
                .map(|(_, n)| *n)
                .unwrap_or(1);
            return Some((id.to_string(), count));
        }
    }
    None
}

fn layout(rect: [f32; 4]) -> Layout {
    Layout { rect }
}

struct Layout {
    rect: [f32; 4],
}

impl Layout {
    fn k(&self) -> f32 {
        (self.rect[2] / 228.0).max(0.5)
    }
    fn x(&self, x: f32) -> f32 {
        self.rect[0] + x * self.k()
    }
    fn y(&self, y: f32) -> f32 {
        self.rect[1] + y * self.k()
    }
    fn xy(&self, x: f32, y: f32) -> [f32; 2] {
        [self.x(x), self.y(y)]
    }
    fn rect(&self, r: [f32; 4]) -> [f32; 4] {
        [self.x(r[0]), self.y(r[1]), r[2] * self.k(), r[3] * self.k()]
    }
}

fn available(host: &dyn ServerHost, player: PlayerRef, selected: &Option<(u32, String)>) -> Option<ItemStack> {
    let (slot, _) = selected.as_ref()?;
    let inv = player.inventory_slots(host)?;
    inv.into_iter().find(|(i, _)| *i == *slot).map(|(_, s)| s)
}

/// Renders the menu's icons and title, reopening the menu in place when the
/// selection or the notice changes.
pub(crate) fn render(host: &mut dyn ServerHost, player: PlayerRef, mut view: View) {
    let mut icons: Vec<Option<ItemStack>> = vec![None; (UC_ROWS * 9) as usize];
    let mut title = String::new();
    match view.kind {
        Kind::Uncrafting => {
            title = format!("{UI_MARK}{}", view.notice);
            if let Some((_, id)) = &view.selected
                && let Some(item) = icon_or(host, id)
            {
                icons[UC_INPUT] = Some(item);
            }
            icons[UC_CRUMBLE] = icon_or(host, "minecraft:crafting_table");
            icons[UC_CLEAR] = icon_or(host, "minecraft:barrier");
            for (i, (id, count)) in view.ingredients.iter().take(UC_OUTPUT_COUNT).enumerate() {
                icons[UC_OUTPUTS + i] = make_stack(host, id, *count);
            }
        }
        Kind::Drying => {
            let now = crate::DRYING_TICKS.load(std::sync::atomic::Ordering::Relaxed);
            let dim = player.entity().level(host).and_then(|l| l.dimension().id(host)).unwrap_or_default();
            let entry = crate::drying_state().lock().unwrap_or_else(|e| e.into_inner())
                .get(&(dim, view.pos))
                .cloned();
            if let Some((result, ready)) = entry {
                let left = ready.saturating_sub(now);
                title = format!("{DRYING_MARK}{result}|{left}");
                icons[DRY_ITEM] = icon_or(host, &result);
                icons[DRY_TAKE] = icon_or(host, "minecraft:clock");
            } else {
                title = format!("{DRYING_MARK}空|0");
            }
        }
    }
    match host.open_menu(
        player.uuid(),
        if view.kind == Kind::Uncrafting { UC_ROWS } else { DRY_ROWS },
        Text::literal(title),
        icons,
        MenuReplace::InPlace,
    ) {
        Ok(Some(window)) => {
            view.window = window;
            if let Ok(mut map) = views().lock() {
                map.insert(player.uuid(), view);
            }
        }
        _ => {}
    }
}

/// Right-click of the uncrafting table: open its menu.
pub(crate) fn open_uncrafting(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
) -> Option<InteractionResult> {
    let view = View {
        kind: Kind::Uncrafting,
        window: -1,
        pos,
        selected: None,
        ingredients: Vec::new(),
        notice: String::new(),
    };
    render(host, player, view);
    Some(InteractionResult::SuccessServer)
}

/// Right-click of a drying rack with an empty hand: open its menu.
pub(crate) fn open_drying(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
) -> Option<InteractionResult> {
    let view = View {
        kind: Kind::Drying,
        window: -1,
        pos,
        selected: None,
        ingredients: Vec::new(),
        notice: String::new(),
    };
    render(host, player, view);
    Some(InteractionResult::SuccessServer)
}

pub(crate) fn close(uuid: u128, window: i32) {
    if let Ok(mut map) = views().lock()
        && map.get(&uuid).is_some_and(|v| v.window == window)
    {
        map.remove(&uuid);
    }
}

pub(crate) fn click(host: &mut dyn ServerHost, event: &mut MenuClickedEvent) -> bool {
    let Some(mut view) = views().lock().unwrap_or_else(|e| e.into_inner()).get(&event.uuid).cloned()
        else { return false };
    if view.window != event.window || host.menu(event.uuid, event.window).is_none() {
        return false;
    }
    let Some(player) = host.player(event.uuid) else { return false };
    let slot = event.slot;
    if !(0..54).contains(&slot) {
        return false;
    }
    match view.kind {
        Kind::Uncrafting => {
            if slot == UC_CRUMBLE as i32 {
                // Disassemble one of the selected item into its ingredients.
                let Some((inv_slot, id)) = view.selected.clone() else {
                    view.notice = "先点背包里的物品".into();
                    render(host, player, view);
                    return true;
                };
                let Some(list) = crate::uncraft_data::RECIPES.iter().find(|(out, _)| *out == id).map(|(_, l)| l.clone()) else {
                    view.notice = format!("{id} 无法解构");
                    render(host, player, view);
                    return true;
                };
                let inv = player.inventory_slots(host).unwrap_or_default();
                let Some((_, held)) = inv.iter().find(|(i, _)| *i == inv_slot) else {
                    view.notice = "物品已不在背包".into();
                    render(host, player, view);
                    return true;
                };
                let count = held.count();
                let left = if count > 1 { make_stack(host, &id, count - 1) } else { None };
                let remaining = player.set_inventory_slot(host, inv_slot, left);
                if remaining.is_err() {
                    view.notice = "无法消耗物品".into();
                    render(host, player, view);
                    return true;
                }
                let mut given = 0usize;
                for (item, qty) in list {
                    let resolved = if let Some(tag) = item.strip_prefix('#') {
                        resolve_tag(host, tag).map(|(i, _)| i).unwrap_or(item.to_string())
                    } else {
                        item.to_string()
                    };
                    if let Some(result) = make_stack(host, &resolved, *qty) {
                        if player.give_stack(host, result).is_ok() {
                            given += 1;
                        }
                    }
                }
                view.notice = format!("解构 {id}，返还 {given} 种材料");
                view.selected = None;
                view.ingredients.clear();
                render(host, player, view);
                return true;
            }
            if slot == UC_CLEAR as i32 {
                view.selected = None;
                view.ingredients.clear();
                view.notice.clear();
                render(host, player, view);
                return true;
            }
            if (UC_OUTPUTS..UC_OUTPUTS + UC_OUTPUT_COUNT).contains(&(slot as usize)) {
                return true;
            }
            if slot == UC_INPUT as i32 {
                return true;
            }
            // A click in the player inventory selects an item to inspect.
            let inv = player.inventory_slots(host).unwrap_or_default();
            if let Some((i, stack)) = inv.into_iter().find(|(i, _)| *i == slot as u32) {
                let id = stack.item().id(host).to_string();
                let list = ingredients(host, &id);
                view.selected = Some((slot as u32, id.clone()));
                if list.is_empty() {
                    view.notice = format!("{id} 无解构配方");
                } else {
                    view.notice = format!("{id} -> {} 种材料", list.len());
                }
                view.ingredients = list;
                render(host, player, view);
                return true;
            }
        }
        Kind::Drying => {
            if slot == DRY_TAKE as i32 {
                let dim = player.entity().level(host).and_then(|l| l.dimension().id(host)).unwrap_or_default();
                let now = crate::DRYING_TICKS.load(std::sync::atomic::Ordering::Relaxed);
                let entry = {
                    let mut map = crate::drying_state().lock().unwrap_or_else(|e| e.into_inner());
                    let key = (dim, view.pos);
                    let entry = map.get(&key).cloned();
                    if let Some((_, ready)) = entry
                        && ready <= now
                    {
                        map.remove(&key);
                        drying_save(host);
                        entry
                    } else {
                        None
                    }
                };
                if let Some((result, _)) = entry
                    && let Some(item) = make_stack(host, &result, 1)
                {
                    let _ = player.give_stack(host, item);
                }
                render(host, player, view);
                return true;
            }
            if slot == DRY_ITEM as i32 {
                return true;
            }
        }
    }
    false
}

/// Draws the labels and, for the drying rack, a progress bar over the panel.
pub(crate) fn render_overlay(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Some((kind, rest)) = ours(event.screen) else { return };
    let l = layout(event.screen.rect);
    let d: &mut dyn DrawContext = &mut *event.draw;
    let [ww, hh] = d.size();
    d.fill([0.0, 0.0, ww, hh], 0x55000000);
    d.fill(l.rect([0.0, 0.0, 228.0, 196.0]), 0xffc6c6c6);
    let title = match kind {
        Kind::Uncrafting => "解构台 — 点击背包物品选择，点工作台图标解构",
        Kind::Drying => "晾晒架",
    };
    d.text(title, l.xy(6.0, 6.0), 0xff404040, false);
    match kind {
        Kind::Uncrafting => {
            d.text("输入", l.xy(8.0, 24.0), 0xff606060, false);
            d.text("材料", l.xy(8.0, 100.0), 0xff606060, false);
            d.text(&rest, l.xy(6.0, 178.0), 0xff404040, false);
        }
        Kind::Drying => {
            let mut parts = rest.splitn(2, '|');
            let item = parts.next().unwrap_or("空");
            let left = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            d.text(item, l.xy(8.0, 24.0), 0xff404040, false);
            let total = crate::DRYING_RECIPES.iter()
                .find(|(_, result, _)| *result == item)
                .map(|(_, _, ticks)| *ticks)
                .unwrap_or(1) as u64;
            let done = total.saturating_sub(left).min(total);
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            d.fill(l.rect([10.0, 104.0, 200.0, 8.0]), 0xff555555);
            d.fill(l.rect([10.0, 104.0, 200.0 * frac, 8.0]), 0xff55aa55);
            d.text(&format!("剩余 {left} tick"), l.xy(10.0, 116.0), 0xff404040, false);
        }
    }
    let _ = host;
}

/// Loads saved drying racks once per world process.
pub(crate) fn drying_load(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(DRYING_FILE) else { return };
    let Ok(bytes) = host.world_data_files().read(&path) else { return };
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    let mut map = crate::drying_state().lock().unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dim), Some(x), Some(y), Some(z), Some(result), Some(ready)) = (
            parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next()
        ) else { continue };
        let (Ok(x), Ok(y), Ok(z), Ok(ready)) = (x.parse::<i32>(), y.parse::<i32>(), z.parse::<i32>(), ready.parse::<u64>())
        else { continue };
        map.insert((dim.to_owned(), [x, y, z]), (result.to_owned(), ready));
    }
}

/// Writes every active drying rack back to the world's bulk data folder.
pub(crate) fn drying_save(host: &dyn ServerHost) {
    let Ok(path) = ConfigPath::new(DRYING_FILE) else { return };
    let map = crate::drying_state().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    for ((dim, [x, y, z]), (result, ready)) in map.iter() {
        out.push_str(&format!("{dim} {x} {y} {z} {result} {ready}\n"));
    }
    let _ = host.world_data_files().write(&path, out.as_bytes());
}

/// Convenience for the `DryingRack` and `UncraftingTable` block parts.
pub(crate) fn on_use_without_item(
    host: &mut dyn ServerHost,
    event: &mut UseWithoutItemEvent<'_>,
    kind: Kind,
) -> Option<InteractionResult> {
    let click = event.click;
    let player = host.player(click.player)?;
    match kind {
        Kind::Uncrafting => open_uncrafting(host, player, click.pos),
        Kind::Drying => open_drying(host, player, click.pos),
    }
}

pub(crate) fn on_use_item_on(
    host: &mut dyn ServerHost,
    event: &mut UseItemOnEvent<'_>,
    kind: Kind,
) -> Option<InteractionResult> {
    let click = event.click;
    let player = host.player(click.player)?;
    match kind {
        Kind::Uncrafting => open_uncrafting(host, player, click.pos),
        Kind::Drying => open_drying(host, player, click.pos),
    }
}
