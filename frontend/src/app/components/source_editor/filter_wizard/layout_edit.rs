//! Changes to own groups and order (tab 4). Only what differs from the provider is kept.

use shared::model::{WizardItemMove, WizardKind, WizardLayout, WizardPreviewGroupDto};

/// The list as far as it is made by hand: everything up to the last moved place. What comes
/// after it keeps the order of the provider, also for new items.
fn moved<T: Clone + PartialEq>(all: &[T], placed: &[T], from: usize, to: usize) -> Vec<T> {
    let last = all.iter().rposition(|x| placed.contains(x));
    let mut list = all.to_vec();
    let item = list.remove(from);
    list.insert(to, item);
    let keep = from.max(to).max(last.unwrap_or(0)) + 1;
    list.truncate(keep);
    list
}

/// Moves a group in the list `names` as it is shown.
pub fn move_group(layout: &mut WizardLayout, kind: WizardKind, names: &[String], from: usize, to: usize) {
    if from == to || from >= names.len() || to >= names.len() {
        return;
    }
    let order = layout.order_mut(kind);
    order.groups = moved(names, &order.groups, from, to);
}

/// Moves an item within its group; `ids` are the items of the group as they are shown.
pub fn move_item(layout: &mut WizardLayout, kind: WizardKind, ids: &[u32], from: usize, to: usize) {
    if from == to || from >= ids.len() || to >= ids.len() {
        return;
    }
    place_items(layout, kind, ids, &[ids[from]], if to > from { to + 1 } else { to });
}

/// Puts the items `moving` before place `at` of a group. `shown` are the items of that group as they
/// are shown; what is moved can be one of them or come from another group.
pub fn place_items(layout: &mut WizardLayout, kind: WizardKind, shown: &[u32], moving: &[u32], at: usize) {
    let (before, after) = shown.split_at(at.min(shown.len()));
    let stays = |id: &&u32| !moving.contains(id);
    let mut list: Vec<u32> = before.iter().filter(stays).chain(moving).chain(after.iter().filter(stays)).copied().collect();
    let placed = &mut layout.order_mut(kind).items;
    // by hand up to the last place that changed or was made by hand before
    let last = list.iter().rposition(|id| moving.contains(id) || (shown.contains(id) && placed.contains(id)));
    let origin = shown.iter().rposition(|id| moving.contains(id));
    list.truncate(last.max(origin).map_or(0, |x| x + 1));
    placed.retain(|id| !shown.contains(id) && !moving.contains(id));
    placed.extend(list);
}

/// Name of a group after the whole-group changes.
pub fn mapped<'a>(layout: &'a WizardLayout, kind: WizardKind, from: &'a str) -> &'a str {
    layout.groups.iter().find(|m| m.kind == kind && m.from == from).map_or(from, |m| &m.to)
}

pub fn same_item(m: &WizardItemMove, kind: WizardKind, input: Option<&str>, id: u32) -> bool {
    m.kind == kind && m.id == id && (m.input.is_none() || input.is_none() || m.input.as_deref() == input)
}

/// Puts one item in the group `to`; `from` is its group without the changes of the wizard.
pub fn put(layout: &mut WizardLayout, kind: WizardKind, input: Option<&str>, id: u32, from: &str, to: &str) {
    layout.items.retain(|m| !same_item(m, kind, input, id));
    if mapped(layout, kind, from) != to {
        layout.items.push(WizardItemMove { kind, input: input.map(str::to_string), id, to: to.to_string() });
    }
}

pub fn also(layout: &mut WizardLayout, kind: WizardKind, input: Option<&str>, id: u32, to: &str) {
    if !layout.also.iter().any(|m| same_item(m, kind, input, id) && m.to == to) {
        layout.also.push(WizardItemMove { kind, input: input.map(str::to_string), id, to: to.to_string() });
    }
}

pub fn not_also(layout: &mut WizardLayout, kind: WizardKind, input: Option<&str>, id: u32, to: &str) {
    layout.also.retain(|m| !(same_item(m, kind, input, id) && m.to == to));
}

/// Gives a group of the own list another name.
pub fn rename(layout: &mut WizardLayout, kind: WizardKind, group: &WizardPreviewGroupDto, to: &str) {
    let old = group.name.clone();
    for m in layout.groups.iter_mut().filter(|m| m.kind == kind && m.to == old) {
        m.to = to.to_string();
    }
    for from in &group.from {
        if *from == old && mapped(layout, kind, from) == old {
            layout.groups.push(shared::model::WizardGroupMove { kind, from: from.clone(), to: to.to_string() });
        }
    }
    layout.groups.retain(|m| m.from != m.to);
    for m in layout.items.iter_mut().chain(&mut layout.also).filter(|m| m.kind == kind && m.to == old) {
        m.to = to.to_string();
    }
    let order = &mut layout.order_mut(kind).groups;
    let renamed: Vec<String> = order.iter().map(|n| if *n == old { to.to_string() } else { n.clone() }).collect();
    order.clear();
    for name in renamed {
        if !order.contains(&name) {
            order.push(name);
        }
    }
    for auto in layout.auto.iter_mut().filter(|a| a.kind == kind && a.group.as_ref() == Some(&old)) {
        auto.group = Some(to.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: WizardKind = WizardKind::Live;

    fn names(list: &[&str]) -> Vec<String> { list.iter().map(ToString::to_string).collect() }

    #[test]
    fn only_the_part_that_was_moved_is_kept() {
        let mut layout = WizardLayout::default();
        move_group(&mut layout, LIVE, &names(&["a", "b", "c", "d", "e"]), 2, 0);
        assert_eq!(layout.live.groups, names(&["c", "a", "b"]));
        move_group(&mut layout, LIVE, &names(&["c", "a", "b", "d", "e"]), 0, 1);
        assert_eq!(layout.live.groups, names(&["a", "c", "b"]));
        move_item(&mut layout, LIVE, &[1, 2, 3, 4], 1, 0);
        move_item(&mut layout, LIVE, &[7, 8, 9], 0, 2);
        assert_eq!(layout.live.items, [2, 1, 8, 9, 7]);
        move_item(&mut layout, LIVE, &[2, 1, 3, 4], 3, 1);
        assert_eq!(layout.live.items, [8, 9, 7, 2, 4, 1, 3]);
    }

    #[test]
    fn items_can_be_put_at_a_place_in_a_group() {
        let mut layout = WizardLayout::default();
        // from another group, between the second and the third
        place_items(&mut layout, LIVE, &[1, 2, 3, 4], &[9], 2);
        assert_eq!(layout.live.items, [1, 2, 9]);
        // several at once, in the order they are given
        place_items(&mut layout, LIVE, &[1, 2, 9, 3, 4], &[9, 4], 0);
        assert_eq!(layout.live.items, [9, 4, 1, 2, 3]);
        // to the end, and to an empty group
        place_items(&mut layout, LIVE, &[9, 4, 1, 2, 3], &[9], 5);
        assert_eq!(layout.live.items, [4, 1, 2, 3, 9]);
        place_items(&mut layout, LIVE, &[], &[4], 0);
        assert_eq!(layout.live.items, [1, 2, 3, 9, 4]);
    }

    #[test]
    fn an_item_back_in_its_own_group_leaves_nothing() {
        let mut layout = WizardLayout::default();
        put(&mut layout, LIVE, None, 5, "News", "Mine");
        put(&mut layout, LIVE, None, 5, "News", "Yours");
        assert_eq!((layout.items.len(), layout.items[0].to.as_str()), (1, "Yours"));
        put(&mut layout, LIVE, None, 5, "News", "News");
        assert!(layout.is_empty());
        also(&mut layout, LIVE, Some("demo"), 5, "Best");
        also(&mut layout, LIVE, Some("demo"), 5, "Best");
        assert_eq!(layout.also.len(), 1);
        not_also(&mut layout, LIVE, Some("demo"), 5, "Best");
        assert!(layout.is_empty());
    }

    #[test]
    fn a_new_name_follows_everywhere_and_back() {
        let mut layout = WizardLayout::default();
        put(&mut layout, LIVE, None, 5, "Sports", "News");
        layout.live.groups = names(&["News", "Sports"]);
        let group = |name: &str| WizardPreviewGroupDto { name: name.into(), from: names(&["News", "Sports"]), ..Default::default() };
        rename(&mut layout, LIVE, &group("News"), "My news");
        assert_eq!(mapped(&layout, LIVE, "News"), "My news");
        assert_eq!(mapped(&layout, LIVE, "Sports"), "Sports", "only one item of it moved");
        assert_eq!((layout.items[0].to.as_str(), layout.live.groups[0].as_str()), ("My news", "My news"));
        rename(&mut layout, LIVE, &group("My news"), "News");
        assert!(layout.groups.is_empty());
    }
}
