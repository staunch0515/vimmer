//! Optional and repeated parts of a video template ([`crate::template`]): "3 to 5 points",
//! "3 to 5 pictures", "a proof scene or none".
//!
//! A **group** in `template.json` lists its items, each a list of slot ids, and the least number
//! of items the template needs (`min`; the most is the number of items). The timeline says what
//! depends on the number of items with three pieces of data, no expressions:
//!
//! - `"$item": "<group>.<k>"` on any object inside an array (a scene, a layer, a sound effect, a
//!   keyframe): the object is there only when the group uses at least `k` items.
//! - `{"$by_count": "<group>", "3": …, "4": …, "5": …}` in place of any value: the entry for the
//!   number of items used (one key for each count from `min` to the most).
//! - `{{count.<group>}}`: the number of items (a number when the string is only that placeholder,
//!   else text). Slot examples may use it too, so a sample "5 things" says "3 things" with three.
//!
//! Which items are used ([`split_values`]): the values may give the count under the group's id
//! (the form always does); then items `1..=n` are used and a blank slot of a used item takes its
//! example. Without a count, an item is given when any of its slots has a value: none given, the
//! sample (the group's `sample` items, else every item, with their examples); else only the given ones, moved up in order to the
//! first places, and example items after them up to `min`. The items used are always the first
//! `n`, so whatever a template draws by position (numbers, the look of the third picture) stays
//! in order.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::template::{placeholders, Slot, TemplateError};

pub const ITEM_KEY: &str = "$item";
pub const BY_COUNT_KEY: &str = "$by_count";
pub const COUNT_PREFIX: &str = "count.";

fn one() -> usize {
    1
}
fn is_one(n: &usize) -> bool {
    *n == 1
}

/// One optional, repeated part of a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Letters, digits and `_`; not a slot id. Also the key of its count in the values.
    pub id: String,
    /// The form's heading for the group ("Points").
    pub label: String,
    /// What one item is called ("point"); empty: the label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item: String,
    /// The least number of items the template needs (default 1).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub min: usize,
    /// Each item's slot ids, in order. Every item has the same shape.
    pub items: Vec<Vec<String>>,
    /// How many items the sample video (the examples alone) uses, and the form starts with.
    /// Absent: all of them. A template saved from a project with three tips that may have up to
    /// six says 3, so its sample is the project again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<usize>,
}

impl Group {
    /// The most items: all of them.
    pub fn max(&self) -> usize {
        self.items.len()
    }
    /// What one item is called.
    pub fn item_name(&self) -> &str {
        if self.item.is_empty() {
            &self.label
        } else {
            &self.item
        }
    }
    /// How many items the sample uses: `sample`, else all of them (kept within `min`..=`max`).
    pub fn sample_count(&self) -> usize {
        self.sample.unwrap_or(self.max()).clamp(self.min.min(self.max()), self.max())
    }
    /// The 1-based item a slot belongs to.
    pub fn item_of(&self, slot: &str) -> Option<usize> {
        self.items.iter().position(|i| i.iter().any(|s| s == slot)).map(|i| i + 1)
    }
    fn error(&self, why: String) -> TemplateError {
        TemplateError::Value {
            slot: self.id.clone(),
            label: self.label.clone(),
            why,
        }
    }
}

/// The number of items each group uses, by group id.
pub type Counts = BTreeMap<String, usize>;

/// Every group at its most: the full sample.
pub fn full_counts(groups: &[Group]) -> Counts {
    groups.iter().map(|g| (g.id.clone(), g.max())).collect()
}

/// The placeholder names the counts fill (`count.<group>`).
pub fn count_tokens(groups: &[Group]) -> Vec<String> {
    groups.iter().map(|g| format!("{COUNT_PREFIX}{}", g.id)).collect()
}

/// The counts as placeholder values (`count.point` → 3).
pub fn count_values(counts: &Counts) -> Map<String, Value> {
    counts
        .iter()
        .map(|(id, n)| (format!("{COUNT_PREFIX}{id}"), Value::from(*n as u64)))
        .collect()
}

pub(crate) fn is_blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

/// The groups agree with the slots and the timeline: ids, sizes, every slot in one item, items of
/// one shape, and every `$item` / `$by_count` / `{{count.*}}` naming a group and a count it has.
pub fn check_groups(groups: &[Group], slots: &[Slot], timeline: &Value) -> Result<(), String> {
    let slot = |id: &str| slots.iter().find(|s| s.id == id);
    let mut ids = BTreeSet::new();
    let mut grouped = BTreeSet::new();
    for g in groups {
        if g.id.is_empty() || !g.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("group id `{}` must be letters, digits and `_`", g.id));
        }
        if slot(&g.id).is_some() || !ids.insert(g.id.as_str()) {
            return Err(format!("group id `{}` is used twice (a group and a slot cannot share an id)", g.id));
        }
        if g.items.is_empty() || g.min > g.max() {
            return Err(format!("group `{}` needs at least one item and `min` at most its {} items", g.id, g.max()));
        }
        if let Some(n) = g.sample.filter(|n| *n < g.min || *n > g.max()) {
            return Err(format!("group `{}`: `sample` is {n}; it must be {} to {}", g.id, g.min, g.max()));
        }
        for (k, item) in g.items.iter().enumerate() {
            if item.is_empty() {
                return Err(format!("item {} of group `{}` has no slots", k + 1, g.id));
            }
            for id in item {
                if slot(id).is_none() {
                    return Err(format!("group `{}` names `{id}`, which is not a slot", g.id));
                }
                if !grouped.insert(id.as_str()) {
                    return Err(format!("slot `{id}` is in more than one item"));
                }
            }
            // Same shape as the first item, so an item's values can move to another place.
            let first = &g.items[0];
            let shape = |i: &[String]| i.iter().map(|id| slot(id).map(|s| (s.kind, s.spoken))).collect::<Vec<_>>();
            if shape(item) != shape(first) {
                return Err(format!(
                    "item {} of group `{}` must have the same kinds of slots, in the same order, as item 1",
                    k + 1,
                    g.id
                ));
            }
        }
    }
    let group = |id: &str| groups.iter().find(|g| g.id == id);
    fn walk(v: &Value, in_array: bool, check: &mut dyn FnMut(&Value, bool) -> Result<(), String>) -> Result<(), String> {
        check(v, in_array)?;
        match v {
            Value::Array(a) => a.iter().try_for_each(|i| walk(i, true, check)),
            Value::Object(o) => o.values().try_for_each(|i| walk(i, false, check)),
            _ => Ok(()),
        }
    }
    walk(timeline, false, &mut |v, in_array| {
        let Value::Object(o) = v else {
            if let Value::String(s) = v {
                for p in placeholders(s) {
                    if let Some(id) = p.strip_prefix(COUNT_PREFIX) {
                        if group(id).is_none() {
                            return Err(format!("`{{{{{p}}}}}` names no group"));
                        }
                    }
                }
            }
            return Ok(());
        };
        if let Some(at) = o.get(ITEM_KEY) {
            let (g, k) = at
                .as_str()
                .and_then(|s| s.rsplit_once('.'))
                .and_then(|(g, k)| Some((group(g)?, k.parse::<usize>().ok()?)))
                .ok_or_else(|| format!("`{ITEM_KEY}: {at}` must be \"<group>.<item>\" with a group of the template"))?;
            if k == 0 || k > g.max() {
                return Err(format!("`{ITEM_KEY}: {at}`: group `{}` has items 1 to {}", g.id, g.max()));
            }
            if !in_array {
                return Err(format!("`{ITEM_KEY}: {at}` must be on an object in a list (a scene, a layer, a sound)"));
            }
        }
        if let Some(by) = o.get(BY_COUNT_KEY) {
            let g = by
                .as_str()
                .and_then(group)
                .ok_or_else(|| format!("`{BY_COUNT_KEY}: {by}` names no group of the template"))?;
            let want: BTreeSet<String> = (g.min..=g.max()).map(|n| n.to_string()).collect();
            let have: BTreeSet<String> = o.keys().filter(|k| *k != BY_COUNT_KEY).cloned().collect();
            if want != have {
                return Err(format!(
                    "`{BY_COUNT_KEY}: {}` must give exactly the counts {} to {}",
                    g.id,
                    g.min,
                    g.max()
                ));
            }
        }
        Ok(())
    })
}

/// Splits `values` into slot values and the number of items each group uses (see the module
/// docs). Without a count the given items are moved up to the first places, so the slot values
/// that come back may be under other ids than they were given.
pub fn split_values(groups: &[Group], values: &Map<String, Value>) -> Result<(Map<String, Value>, Counts), TemplateError> {
    let mut out = values.clone();
    let mut counts = Counts::new();
    for g in groups {
        let filled = |out: &Map<String, Value>, item: &[String]| item.iter().any(|id| !is_blank(out.get(id)));
        let n = match out.remove(&g.id) {
            Some(given) if !is_blank(Some(&given)) => {
                let n = match &given {
                    Value::Number(n) => n.as_u64(),
                    Value::String(s) => s.trim().parse::<u64>().ok(),
                    _ => None,
                }
                .ok_or_else(|| g.error(format!("the number of {}s must be a whole number", g.item_name().to_lowercase())))?
                    as usize;
                if n < g.min || n > g.max() {
                    return Err(g.error(format!("{n} {}s; this template takes {} to {}", g.item_name().to_lowercase(), g.min, g.max())));
                }
                if let Some(k) = (n..g.max()).find(|&k| filled(&out, &g.items[k])) {
                    return Err(g.error(format!(
                        "{} {} is filled in, but only {n} are used",
                        g.item_name(),
                        k + 1
                    )));
                }
                n
            }
            _ => {
                let given: Vec<usize> = (0..g.max()).filter(|&k| filled(&out, &g.items[k])).collect();
                if given.is_empty() {
                    g.sample_count()
                } else {
                    // The given items, moved up in order; what was left of the others goes.
                    let moved: Vec<Vec<Option<Value>>> = given
                        .iter()
                        .map(|&k| g.items[k].iter().map(|id| out.get(id).cloned()).collect())
                        .collect();
                    for id in g.items.iter().flatten() {
                        out.remove(id);
                    }
                    for (place, item_values) in moved.into_iter().enumerate() {
                        for (id, v) in g.items[place].iter().zip(item_values) {
                            if let Some(v) = v {
                                out.insert(id.clone(), v);
                            }
                        }
                    }
                    given.len().max(g.min)
                }
            }
        };
        counts.insert(g.id.clone(), n);
    }
    Ok((out, counts))
}

/// A model's values, settled the way the form keeps them: in each group the items written moved
/// up in order and the group's count under its id. Unlike [`split_values`] an untouched group is
/// not the full sample: a model that wrote none of a group's items says the video is better
/// without them, so the count is the group's least (`min`; with `min: 0` the part is left out).
/// A group whose count `values` already gives is left as it is.
pub fn settle_counts(groups: &[Group], values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = values.clone();
    for g in groups.iter().filter(|g| !values.contains_key(&g.id)) {
        let given: Vec<usize> = (0..g.max()).filter(|&k| g.items[k].iter().any(|id| !is_blank(out.get(id)))).collect();
        let moved: Vec<Vec<Option<Value>>> = given.iter().map(|&k| g.items[k].iter().map(|id| out.get(id).cloned()).collect()).collect();
        for id in g.items.iter().flatten() {
            out.remove(id);
        }
        for (place, item_values) in moved.into_iter().enumerate() {
            for (id, v) in g.items[place].iter().zip(item_values) {
                if let Some(v) = v {
                    out.insert(id.clone(), v);
                }
            }
        }
        out.insert(g.id.clone(), Value::from(given.len().max(g.min) as u64));
    }
    out
}

/// `timeline` with what the counts leave out removed (`$item` beyond its group's count) and every
/// `$by_count` replaced by its entry. Placeholders are left as they are. When the first scene was
/// left out, the new first scene loses its transition (the first scene cannot have one).
pub fn prune_timeline(timeline: &Value, counts: &Counts) -> Value {
    let first_dropped = timeline["scenes"].get(0).is_some_and(|s| !kept(s, counts));
    let mut out = prune(timeline, counts);
    if first_dropped {
        if let Some(first) = out["scenes"].get_mut(0).and_then(Value::as_object_mut) {
            first.remove("transition_in");
        }
    }
    out
}

/// Whether an object with `$item` is used at these counts (anything else always is).
fn kept(v: &Value, counts: &Counts) -> bool {
    let Some(at) = v.get(ITEM_KEY).and_then(Value::as_str) else { return true };
    let Some((g, k)) = at.rsplit_once('.') else { return true };
    match (counts.get(g), k.parse::<usize>()) {
        (Some(n), Ok(k)) => k <= *n,
        _ => true,
    }
}

fn prune(v: &Value, counts: &Counts) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().filter(|i| kept(i, counts)).map(|i| prune(i, counts)).collect()),
        Value::Object(o) => {
            if let Some(g) = o.get(BY_COUNT_KEY).and_then(Value::as_str) {
                if let Some(entry) = counts.get(g).and_then(|n| o.get(&n.to_string())) {
                    return prune(entry, counts);
                }
            }
            Value::Object(o.iter().filter(|(k, _)| *k != ITEM_KEY).map(|(k, i)| (k.clone(), prune(i, counts))).collect())
        }
        other => other.clone(),
    }
}

/// Every combination of counts [`crate::template::Template::check`] fills: all groups at their
/// most, all at their least, and each group at each of its counts with the others at their most.
/// (The sample's counts are among these: each group's count is in its range.)
pub fn counts_to_check(groups: &[Group]) -> Vec<Counts> {
    let full = full_counts(groups);
    let mut out = vec![full.clone()];
    out.push(groups.iter().map(|g| (g.id.clone(), g.min)).collect());
    for g in groups {
        for n in g.min..g.max() {
            let mut c = full.clone();
            c.insert(g.id.clone(), n);
            out.push(c);
        }
    }
    out.dedup();
    out
}

/// The values that make a fill use exactly `counts` (each group's count under its id).
pub fn count_keys(counts: &Counts) -> Map<String, Value> {
    counts.iter().map(|(g, n)| (g.clone(), Value::from(*n as u64))).collect()
}

#[cfg(test)]
#[path = "template_groups_tests.rs"]
mod tests;
