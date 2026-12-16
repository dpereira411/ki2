// Port of the schematic-facing parts of KiCad's `NET_SETTINGS` (common/project/net_settings.cpp):
// netclass loading, pattern assignments, bus-pattern expansion and effective netclass
// resolution. Board-only netclass parameters are tracked only as "has a value" flags because
// `makeEffectiveNetclass()` / `addMissingDefaults()` decide constituent membership from them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::string_utils::escape_string_netname;

pub const DEFAULT_NETCLASS: &str = "Default";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetClass {
    pub name: String,
    pub priority: i32,
    pub has_clearance: bool,
    pub has_track_width: bool,
    pub has_via_diameter: bool,
    pub has_via_drill: bool,
    pub has_uvia_diameter: bool,
    pub has_uvia_drill: bool,
    pub has_diff_pair_width: bool,
    pub has_diff_pair_gap: bool,
    pub has_wire_width: bool,
    pub has_bus_width: bool,
    // upstream: NETCLASS::GetWireWidth()/GetBusWidth() schematic values (IU);
    // None mirrors m_wireWidth/m_busWidth unset (GetWireWidth() == -1).
    // Project JSON stores these in mils (getInSchUnits: MilsToIU).
    pub wire_width_iu: Option<i32>,
    pub bus_width_iu: Option<i32>,
    pub tuning_profile: String,
}

// upstream: NETCLASS::NETCLASS( const wxString&, bool aInitWithDefaults )
// parity_status: partial
// local_kind: upstream-native
// divergence: only parameter presence is stored, not values; aInitWithDefaults marks every
//   parameter present like NETCLASS::ResetParameters does
// local_only_reason: none
// replaced_by: none
// remove_when: none
impl NetClass {
    pub fn new(name: &str, init_with_defaults: bool) -> Self {
        Self {
            name: name.to_string(),
            priority: if name == DEFAULT_NETCLASS {
                i32::MAX
            } else {
                0
            },
            has_clearance: init_with_defaults,
            has_track_width: init_with_defaults,
            has_via_diameter: init_with_defaults,
            has_via_drill: init_with_defaults,
            has_uvia_diameter: init_with_defaults,
            has_uvia_drill: init_with_defaults,
            has_diff_pair_width: init_with_defaults,
            has_diff_pair_gap: init_with_defaults,
            has_wire_width: init_with_defaults,
            has_bus_width: init_with_defaults,
            wire_width_iu: init_with_defaults.then_some(1524),
            bus_width_iu: init_with_defaults.then_some(3048),
            tuning_profile: String::new(),
        }
    }

    pub fn has_tuning_profile(&self) -> bool {
        !self.tuning_profile.is_empty()
    }
}

// upstream: NETCLASS::GetName for a netclass with constituents
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveNetClass {
    pub constituents: Vec<String>,
}

impl EffectiveNetClass {
    pub fn name(&self) -> String {
        self.constituents.join(",")
    }
}

// upstream: EDA_COMBINED_MATCHER( pattern, CTX_NETCLASS )
// parity_status: partial
// local_kind: upstream-native
// divergence: the EDA_PATTERN_MATCH_REGEX_ANCHORED branch matches only patterns without regex
//   metacharacters (as an exact string); full wxRE_ADVANCED regex syntax is not implemented.
//   EDA_PATTERN_MATCH_WILDCARD_ANCHORED is ported fully.
// local_only_reason: no regex engine dependency in the crate
// replaced_by: none
// remove_when: a regex engine is available for the anchored-regex matcher
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetclassMatcher {
    pattern: String,
}

impl NetclassMatcher {
    pub fn new(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_string(),
        }
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    // upstream: EDA_COMBINED_MATCHER::StartsWith
    pub fn starts_with(&self, term: &str) -> bool {
        self.regex_anchored_matches(term) || wildcard_anchored_matches(&self.pattern, term)
    }

    fn regex_anchored_matches(&self, term: &str) -> bool {
        let pattern = self.pattern.strip_prefix('^').unwrap_or(&self.pattern);
        let pattern = pattern.strip_suffix('$').unwrap_or(pattern);

        if pattern.chars().any(|ch| ".*+?^${}()|[]\\".contains(ch)) {
            return false;
        }

        pattern == term
    }
}

// upstream: EDA_PATTERN_MATCH_WILDCARD_ANCHORED::SetPattern + EDA_PATTERN_MATCH_REGEX::Find
// parity_status: same
// local_kind: upstream-native
// divergence: matches the compiled `^...$` wildcard regex directly instead of compiling it
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn wildcard_anchored_matches(pattern: &str, term: &str) -> bool {
    let pattern = pattern.chars().collect::<Vec<_>>();
    let term = term.chars().collect::<Vec<_>>();
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;

    while t < term.len() {
        if p < pattern.len() && (pattern[p] == '?' || (pattern[p] != '*' && pattern[p] == term[t]))
        {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }

    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }

    p == pattern.len()
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetSettings {
    pub default_netclass: NetClass,
    pub netclasses: BTreeMap<String, NetClass>,
    pub pattern_assignments: Vec<(NetclassMatcher, String)>,
}

impl Default for NetSettings {
    // upstream: NET_SETTINGS::NET_SETTINGS default netclass construction
    fn default() -> Self {
        Self {
            default_netclass: NetClass::new(DEFAULT_NETCLASS, true),
            netclasses: BTreeMap::new(),
            pattern_assignments: Vec::new(),
        }
    }
}

// upstream: NET_SETTINGS readNetClass lambda with getInPcbUnits / getInSchUnits
// parity_status: partial
// local_kind: upstream-native
// divergence: a missing "priority" falls back to the value schema migration would assign for
//   the default class (INT_MAX) and 0 otherwise instead of throwing
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn read_net_class(entry: &Value) -> NetClass {
    let name = entry["name"].as_str().unwrap_or_default();
    let mut nc = NetClass::new(name, false);
    let has_number = |key: &str| entry.get(key).is_some_and(Value::is_number);

    if let Some(priority) = entry.get("priority").and_then(Value::as_i64) {
        nc.priority = priority.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    }

    nc.tuning_profile = entry
        .get("tuning_profile")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    nc.has_clearance = has_number("clearance");
    nc.has_track_width = has_number("track_width");
    nc.has_via_diameter = has_number("via_diameter");
    nc.has_via_drill = has_number("via_drill");
    nc.has_uvia_diameter = has_number("microvia_diameter");
    nc.has_uvia_drill = has_number("microvia_drill");
    nc.has_diff_pair_width = has_number("diff_pair_width");
    nc.has_diff_pair_gap = has_number("diff_pair_gap");
    nc.has_wire_width = has_number("wire_width");
    nc.has_bus_width = has_number("bus_width");
    nc.wire_width_iu = entry
        .get("wire_width")
        .and_then(Value::as_f64)
        .map(|mils| (mils * 254.0).round() as i32);
    nc.bus_width_iu = entry
        .get("bus_width")
        .and_then(Value::as_f64)
        .map(|mils| (mils * 254.0).round() as i32);
    nc
}

// upstream: isEscaped (net_settings.cpp static helper)
fn is_escaped(chars: &[char], pos: usize) -> bool {
    let mut backslashes = 0usize;
    let mut index = pos;

    while index > 0 && chars[index - 1] == '\\' {
        backslashes += 1;
        index -= 1;
    }

    backslashes % 2 == 1
}

// upstream: isSuperSubOverbar (net_settings.cpp static helper)
fn is_super_sub_overbar(ch: char) -> bool {
    matches!(ch, '_' | '^' | '~')
}

impl NetSettings {
    // upstream: NET_SETTINGS "classes" and "netclass_patterns" PARAM_LAMBDA loaders
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: "netclass_assignments" is not loaded; CONNECTION_GRAPH::Recalculate clears
    //   and rebuilds label assignments before any export reads them
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn from_project_json(json: &Value) -> Self {
        let mut settings = Self::default();
        let net_settings = &json["net_settings"];

        if let Some(classes) = net_settings.get("classes").and_then(Value::as_array) {
            for entry in classes {
                if !entry.is_object() || entry.get("name").is_none() {
                    continue;
                }

                let nc = read_net_class(entry);

                if nc.name == DEFAULT_NETCLASS {
                    settings.default_netclass = nc;
                } else {
                    settings.netclasses.insert(nc.name.clone(), nc);
                }
            }
        }

        if let Some(patterns) = net_settings
            .get("netclass_patterns")
            .and_then(Value::as_array)
        {
            for entry in patterns {
                let (Some(pattern), Some(netclass)) = (
                    entry.get("pattern").and_then(Value::as_str),
                    entry.get("netclass").and_then(Value::as_str),
                ) else {
                    continue;
                };

                Self::for_each_bus_member(pattern, &mut |member| {
                    settings.add_single_pattern_assignment(member, netclass);
                });
            }
        }

        settings
    }

    // upstream: NET_SETTINGS::addSinglePatternAssignment
    fn add_single_pattern_assignment(&mut self, pattern: &str, netclass: &str) {
        if self
            .pattern_assignments
            .iter()
            .any(|(matcher, name)| matcher.pattern() == pattern && name == netclass)
        {
            return;
        }

        self.pattern_assignments
            .push((NetclassMatcher::new(pattern), netclass.to_string()));
    }

    // upstream: NET_SETTINGS::ParseBusVector
    // parity_status: same
    // local_kind: upstream-native
    // divergence: returns `(prefix, members)` instead of filling optional out-parameters
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn parse_bus_vector(bus: &str) -> Option<(String, Vec<String>)> {
        let chars = bus.chars().collect::<Vec<_>>();
        let len = chars.len();
        let mut i = 0usize;
        let mut prefix = String::new();
        let mut suffix = String::new();
        let mut brace_nesting = 0i32;
        let mut in_quotes = false;

        while i < len {
            let ch = chars[i];

            if ch == '"' && !is_escaped(&chars, i) {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }

            if in_quotes {
                if ch == '\\' && i + 1 < len {
                    i += 1;
                    prefix.push(chars[i]);
                } else {
                    prefix.push(ch);
                }
                i += 1;
                continue;
            }

            if ch == '{' {
                if i > 0 && is_super_sub_overbar(chars[i - 1]) {
                    brace_nesting += 1;
                    prefix.pop();
                    i += 1;
                    continue;
                }

                return None;
            } else if ch == '}' {
                brace_nesting -= 1;
                i += 1;
                continue;
            }

            if ch == '\\' && i + 1 < len && chars[i + 1] == ' ' {
                i += 1;
                prefix.push(chars[i]);
                i += 1;
                continue;
            }

            if ch == ' ' || ch == ']' {
                return None;
            }

            if ch == '[' {
                break;
            }

            prefix.push(ch);
            i += 1;
        }

        i += 1;

        if i >= len {
            return None;
        }

        let mut tmp = String::new();
        let mut begin = 0i64;
        let mut end = 0i64;

        while i < len {
            if chars[i] == '.' && i + 1 < len && chars[i + 1] == '.' {
                begin = tmp.parse().unwrap_or(0);
                i += 2;
                break;
            }

            if !chars[i].is_ascii_digit() {
                return None;
            }

            tmp.push(chars[i]);
            i += 1;
        }

        tmp.clear();

        if i >= len {
            return None;
        }

        while i < len {
            if chars[i] == ']' {
                end = tmp.parse().unwrap_or(0);
                i += 1;
                break;
            }

            if !chars[i].is_ascii_digit() {
                return None;
            }

            tmp.push(chars[i]);
            i += 1;
        }

        while i < len {
            match chars[i] {
                '}' => brace_nesting -= 1,
                ch @ ('+' | '-' | 'P' | 'N') => suffix.push(ch),
                _ => return None,
            }
            i += 1;
        }

        if brace_nesting != 0 || begin == end {
            return None;
        }

        if begin > end {
            std::mem::swap(&mut begin, &mut end);
        }

        let members = (begin..=end)
            .map(|index| format!("{prefix}{index}{suffix}"))
            .collect();
        Some((prefix, members))
    }

    // upstream: NET_SETTINGS::ParseBusGroup
    // parity_status: same
    // local_kind: upstream-native
    // divergence: returns `(prefix, members)` instead of filling optional out-parameters
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn parse_bus_group(group: &str) -> Option<(String, Vec<String>)> {
        let chars = group.chars().collect::<Vec<_>>();
        let len = chars.len();
        let mut i = 0usize;
        let mut prefix = String::new();
        let mut tmp = String::new();
        let mut members = Vec::new();
        let mut brace_nesting = 0i32;
        let mut in_quotes = false;
        let escape_spaces_for_bus = |member: &str| member.replace(' ', "\\ ");

        while i < len {
            let ch = chars[i];

            if ch == '"' && !is_escaped(&chars, i) {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }

            if in_quotes {
                if ch == '\\' && i + 1 < len {
                    i += 1;
                    prefix.push(chars[i]);
                } else {
                    prefix.push(ch);
                }
                i += 1;
                continue;
            }

            if ch == '{' {
                if i > 0 && is_super_sub_overbar(chars[i - 1]) {
                    brace_nesting += 1;
                    prefix.pop();
                    i += 1;
                    continue;
                }

                break;
            } else if ch == '}' {
                brace_nesting -= 1;
                i += 1;
                continue;
            }

            if ch == '\\' && i + 1 < len && chars[i + 1] == ' ' {
                i += 1;
                prefix.push(chars[i]);
                i += 1;
                continue;
            }

            if ch == ' ' || ch == '[' || ch == ']' {
                return None;
            }

            prefix.push(ch);
            i += 1;
        }

        if brace_nesting != 0 {
            return None;
        }

        i += 1;

        if i >= len {
            return None;
        }

        in_quotes = false;

        while i < len {
            let ch = chars[i];

            if ch == '"' && !is_escaped(&chars, i) {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }

            if in_quotes {
                if ch == '\\' && i + 1 < len {
                    i += 1;
                    tmp.push(chars[i]);
                } else {
                    tmp.push(ch);
                }
                i += 1;
                continue;
            }

            if ch == '{' {
                if i > 0 && is_super_sub_overbar(chars[i - 1]) {
                    brace_nesting += 1;
                    tmp.pop();
                    i += 1;
                    continue;
                }

                return None;
            } else if ch == '}' {
                if brace_nesting != 0 {
                    brace_nesting -= 1;
                    i += 1;
                    continue;
                }

                if !tmp.is_empty() {
                    members.push(escape_string_netname(&escape_spaces_for_bus(&tmp)));
                }

                return Some((prefix, members));
            }

            if ch == '\\' && i + 1 < len && chars[i + 1] == ' ' {
                i += 1;
                tmp.push(chars[i]);
                i += 1;
                continue;
            }

            if ch == ' ' || ch == ',' {
                if !tmp.is_empty() {
                    members.push(escape_string_netname(&escape_spaces_for_bus(&tmp)));
                }

                tmp.clear();
                i += 1;
                continue;
            }

            tmp.push(ch);
            i += 1;
        }

        None
    }

    // upstream: NET_SETTINGS::ForEachBusMember
    // parity_status: same
    // local_kind: upstream-native
    // divergence: none
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn for_each_bus_member(bus_pattern: &str, function: &mut dyn FnMut(&str)) {
        if let Some((_, members)) = Self::parse_bus_vector(bus_pattern) {
            for member in &members {
                function(member);
            }
        } else if let Some((_, members)) = Self::parse_bus_group(bus_pattern) {
            for member in &members {
                Self::for_each_bus_member(member, function);
            }
        } else {
            function(bus_pattern);
        }
    }

    fn explicit_netclass(&self, name: &str) -> Option<NetClass> {
        if name == DEFAULT_NETCLASS {
            return Some(self.default_netclass.clone());
        }

        self.netclasses.get(name).cloned()
    }

    // upstream: NET_SETTINGS::GetEffectiveNetClass
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: label assignments are passed in instead of read from
    //   m_netClassLabelAssignments; the effective-netclass cache is not kept (results are pure);
    //   only constituent names are produced, not merged parameter values
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn get_effective_net_class(
        &self,
        net_name: &str,
        label_assignments: &BTreeMap<String, BTreeSet<String>>,
    ) -> EffectiveNetClass {
        let default = || EffectiveNetClass {
            constituents: vec![self.default_netclass.name.clone()],
        };

        if net_name.is_empty() {
            return default();
        }

        // getExplicitNetclass / getOrAddImplicitNetcless: implicit classes have no parameters
        // and priority INT_MAX - 1.
        let resolve = |name: &str| {
            self.explicit_netclass(name).unwrap_or_else(|| {
                let mut implicit = NetClass::new(name, false);
                implicit.priority = i32::MAX - 1;
                implicit
            })
        };
        let mut resolved = BTreeMap::<String, NetClass>::new();

        if let Some(names) = label_assignments.get(net_name) {
            for name in names {
                let nc = resolve(name);
                resolved.insert(nc.name.clone(), nc);
            }
        }

        for (matcher, name) in &self.pattern_assignments {
            if matcher.starts_with(net_name) {
                let nc = resolve(name);
                resolved.insert(nc.name.clone(), nc);
            }
        }

        if resolved.is_empty() {
            let mut shared: Option<EffectiveNetClass> = None;
            let mut all_same = true;
            let mut is_bus_pattern = false;

            Self::for_each_bus_member(net_name, &mut |member| {
                if member == net_name {
                    return;
                }

                is_bus_pattern = true;

                if !all_same {
                    return;
                }

                let member_nc = self.get_effective_net_class(member, label_assignments);

                match &shared {
                    None => shared = Some(member_nc),
                    Some(shared_nc) if shared_nc.name() != member_nc.name() => all_same = false,
                    Some(_) => {}
                }
            });

            if let Some(shared) = shared {
                if is_bus_pattern && all_same && shared.name() != DEFAULT_NETCLASS {
                    return shared;
                }
            }

            return default();
        }

        let mut constituents = resolved.into_values().collect::<Vec<_>>();
        self.make_effective_netclass(&mut constituents);
        EffectiveNetClass {
            constituents: constituents.into_iter().map(|nc| nc.name).collect(),
        }
    }

    // upstream: NET_SETTINGS::makeEffectiveNetclass
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: only constituent ordering and the default-netclass completion are computed
    // local_only_reason: parameter values are not consumed by schematic exports
    // replaced_by: none
    // remove_when: none
    fn make_effective_netclass(&self, constituents: &mut Vec<NetClass>) {
        constituents.sort_by(|lhs, rhs| {
            lhs.priority
                .cmp(&rhs.priority)
                .then_with(|| lhs.name.cmp(&rhs.name))
        });

        let mut effective = NetClass::new("", false);

        for nc in constituents.iter().rev() {
            effective.has_clearance |= nc.has_clearance;
            effective.has_track_width |= nc.has_track_width;
            effective.has_via_diameter |= nc.has_via_diameter;
            effective.has_via_drill |= nc.has_via_drill;
            effective.has_uvia_diameter |= nc.has_uvia_diameter;
            effective.has_uvia_drill |= nc.has_uvia_drill;
            effective.has_diff_pair_width |= nc.has_diff_pair_width;
            effective.has_diff_pair_gap |= nc.has_diff_pair_gap;
            effective.has_wire_width |= nc.has_wire_width;
            effective.has_bus_width |= nc.has_bus_width;

            if nc.has_tuning_profile() {
                effective.tuning_profile = nc.tuning_profile.clone();
            }
        }

        if self.add_missing_defaults(&effective) {
            constituents.push(self.default_netclass.clone());
        }
    }

    // upstream: NET_SETTINGS::addMissingDefaults
    // parity_status: same
    // local_kind: upstream-native
    // divergence: reports whether the default class is needed instead of copying its values
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn add_missing_defaults(&self, nc: &NetClass) -> bool {
        !nc.has_clearance
            || !nc.has_track_width
            || !nc.has_via_diameter
            || !nc.has_via_drill
            || !nc.has_uvia_diameter
            || !nc.has_uvia_drill
            || !nc.has_diff_pair_width
            || !nc.has_diff_pair_gap
            || !nc.has_wire_width
            || !nc.has_bus_width
            || (!nc.has_tuning_profile() && self.default_netclass.has_tuning_profile())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn complete(name: &str, priority: i32) -> Value {
        json!({
            "name": name, "priority": priority, "clearance": 0.2, "track_width": 0.2,
            "via_diameter": 0.6, "via_drill": 0.3, "microvia_diameter": 0.3,
            "microvia_drill": 0.1, "diff_pair_width": 0.2, "diff_pair_gap": 0.25,
            "wire_width": 6, "bus_width": 12
        })
    }

    fn settings() -> NetSettings {
        NetSettings::from_project_json(&json!({
            "net_settings": {
                "classes": [
                    complete("Default", i32::MAX),
                    { "name": "CLASS1", "priority": 2, "pcb_color": "rgba(0,0,0,0)" },
                    { "name": "CLASS2", "priority": 1 },
                    complete("CLASS_COMPLETE", 0)
                ],
                "netclass_patterns": [
                    { "pattern": "/IN[0..1]", "netclass": "CLASS2" },
                    { "pattern": "/OUT*", "netclass": "CLASS_COMPLETE" }
                ]
            }
        }))
    }

    fn assignments(pairs: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
        pairs
            .iter()
            .map(|(net, classes)| {
                (
                    net.to_string(),
                    classes.iter().map(|class| class.to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn effective_netclass_composes_like_make_effective_netclass() {
        let settings = settings();
        let labels = assignments(&[
            ("/A0", &["CLASS1", "CLASS3"]),
            ("/SIG", &["CLASS1", "CLASS2"]),
            ("/N2", &["CLASS_COMPLETE"]),
            ("/N3", &["CLASS3", "CLASS4", "CLASS_COMPLETE"]),
        ]);

        let name = |net: &str| settings.get_effective_net_class(net, &labels).name();
        assert_eq!(name("/A0"), "CLASS1,CLASS3,Default");
        assert_eq!(name("/SIG"), "CLASS2,CLASS1,Default");
        assert_eq!(name("/N2"), "CLASS_COMPLETE");
        assert_eq!(name("/N3"), "CLASS_COMPLETE,CLASS3,CLASS4");
        assert_eq!(name("/OTHER"), "Default");
        assert_eq!(name(""), "Default");
    }

    #[test]
    fn pattern_assignments_expand_buses_and_match_wildcards() {
        let settings = settings();
        let labels = BTreeMap::new();
        let name = |net: &str| settings.get_effective_net_class(net, &labels).name();

        assert_eq!(name("/IN0"), "CLASS2,Default");
        assert_eq!(name("/IN1"), "CLASS2,Default");
        assert_eq!(name("/IN2"), "Default");
        assert_eq!(name("/OUTX"), "CLASS_COMPLETE");
        // A bus whose members all share a non-default class inherits it.
        assert_eq!(name("/IN[0..1]"), "CLASS2,Default");
        assert_eq!(name("/IN[0..2]"), "Default");
    }

    #[test]
    fn bus_parsers_follow_net_settings_rules() {
        assert_eq!(
            NetSettings::parse_bus_vector("D[3..1]+"),
            Some((
                "D".to_string(),
                vec!["D1+".to_string(), "D2+".to_string(), "D3+".to_string()]
            ))
        );
        assert_eq!(NetSettings::parse_bus_vector("D[1..1]"), None);
        assert_eq!(NetSettings::parse_bus_vector("A B[0..1]"), None);
        assert_eq!(
            NetSettings::parse_bus_group("BUS{SIGNAL A[0..1] x/y}"),
            Some((
                "BUS".to_string(),
                vec![
                    "SIGNAL".to_string(),
                    "A[0..1]".to_string(),
                    "x{slash}y".to_string()
                ]
            ))
        );
        assert_eq!(NetSettings::parse_bus_group("PLAIN"), None);
    }

    // Upstream: qa/tests/eeschema/test_bus_parsing.cpp (BusParsing suite, issues
    // #22872/#22873) — assertion-for-assertion over NET_SETTINGS::ParseBusVector,
    // ParseBusGroup and ForEachBusMember: escaped/quoted spaces in prefixes and
    // members (members re-escaped for recursion), and ~{}/^{}/_{} formatting codes.
    // The two ::PrintBusForUI cases are GUI-only (bus-unfold menu display helper,
    // called only from sch_line_wire_bus_tool.cpp) and stay out of Phase 1 scope.
    #[test]
    fn bus_parsing_matches_upstream_test_bus_parsing_cases() {
        let members = |input: &str| {
            let mut expanded = Vec::new();
            NetSettings::for_each_bus_member(input, &mut |member| {
                expanded.push(member.to_string())
            });
            expanded
        };

        // ::ParsesFormattedVectorBus
        assert_eq!(
            NetSettings::parse_bus_vector("D_{[1..2]}"),
            Some(("D".to_string(), vec!["D1".to_string(), "D2".to_string()]))
        );

        // ::ParsesFormattedGroupWithVectorMember
        assert_eq!(
            NetSettings::parse_bus_group("MEM{D_{[1..2]} ~{LATCH}}"),
            Some((
                "MEM".to_string(),
                vec!["D[1..2]".to_string(), "LATCH".to_string()]
            ))
        );

        // ::RejectsUnescapedSpacesInBusVector
        assert_eq!(NetSettings::parse_bus_vector("Data Bus[1..4]"), None);

        // ::ParsesBackslashEscapedSpacesInBusVector
        assert_eq!(
            NetSettings::parse_bus_vector("Data\\ Bus[1..2]"),
            Some((
                "Data Bus".to_string(),
                vec!["Data Bus1".to_string(), "Data Bus2".to_string()]
            ))
        );

        // ::ParsesQuotedSpacesInBusVector
        assert_eq!(
            NetSettings::parse_bus_vector("\"Data Bus\"[1..2]"),
            Some((
                "Data Bus".to_string(),
                vec!["Data Bus1".to_string(), "Data Bus2".to_string()]
            ))
        );

        // ::RejectsUnescapedSpacesInBusGroupPrefix
        assert_eq!(NetSettings::parse_bus_group("My Bus{NET1 NET2}"), None);

        // ::ParsesBackslashEscapedSpacesInBusGroupPrefix
        assert_eq!(
            NetSettings::parse_bus_group("My\\ Bus{NET1 NET2}"),
            Some((
                "My Bus".to_string(),
                vec!["NET1".to_string(), "NET2".to_string()]
            ))
        );

        // ::ParsesQuotedSpacesInBusGroupPrefix
        assert_eq!(
            NetSettings::parse_bus_group("\"My Bus\"{NET1 NET2}"),
            Some((
                "My Bus".to_string(),
                vec!["NET1".to_string(), "NET2".to_string()]
            ))
        );

        // ::ParsesBackslashEscapedSpacesInBusGroupMembers — members are stored with
        // re-escaped spaces so ForEachBusMember recursion works.
        assert_eq!(
            NetSettings::parse_bus_group("BUS{Net\\ One Net\\ Two}"),
            Some((
                "BUS".to_string(),
                vec!["Net\\ One".to_string(), "Net\\ Two".to_string()]
            ))
        );

        // ::ParsesQuotedSpacesInBusGroupMembers
        assert_eq!(
            NetSettings::parse_bus_group("BUS{\"Net One\" \"Net Two\"}"),
            Some((
                "BUS".to_string(),
                vec!["Net\\ One".to_string(), "Net\\ Two".to_string()]
            ))
        );

        // ::ParsesMixedEscapingInBusGroup
        assert_eq!(
            NetSettings::parse_bus_group("BUS{\"Net One\" Net\\ Two PLAIN}"),
            Some((
                "BUS".to_string(),
                vec![
                    "Net\\ One".to_string(),
                    "Net\\ Two".to_string(),
                    "PLAIN".to_string()
                ]
            ))
        );

        // ::ForEachBusMemberExpandsVectorWithSpacesInGroup
        assert_eq!(
            members("BUS{\"Data Bus\"[1..2] PLAIN}"),
            vec![
                "Data Bus1".to_string(),
                "Data Bus2".to_string(),
                "PLAIN".to_string()
            ]
        );

        // ::ForEachBusMemberExpandsEscapedVectorInGroup
        assert_eq!(
            members("BUS{Data\\ Bus[1..2] PLAIN}"),
            vec![
                "Data Bus1".to_string(),
                "Data Bus2".to_string(),
                "PLAIN".to_string()
            ]
        );

        // ::ParsesOverbarInVectorBusPrefix (issue #22873)
        assert_eq!(
            NetSettings::parse_bus_vector("bus_~{label}[0..2]"),
            Some((
                "bus_label".to_string(),
                vec![
                    "bus_label0".to_string(),
                    "bus_label1".to_string(),
                    "bus_label2".to_string()
                ]
            ))
        );

        // ::ParsesSuperscriptInVectorBusPrefix
        assert_eq!(
            NetSettings::parse_bus_vector("bus_^{label}[0..2]"),
            Some((
                "bus_label".to_string(),
                vec![
                    "bus_label0".to_string(),
                    "bus_label1".to_string(),
                    "bus_label2".to_string()
                ]
            ))
        );

        // ::ParsesSubscriptInVectorBusPrefix
        assert_eq!(
            NetSettings::parse_bus_vector("bus__{label}[0..2]"),
            Some((
                "bus_label".to_string(),
                vec![
                    "bus_label0".to_string(),
                    "bus_label1".to_string(),
                    "bus_label2".to_string()
                ]
            ))
        );

        // ::ParsesOverbarInGroupBusPrefix
        assert_eq!(
            NetSettings::parse_bus_group("bus_~{label}{net1 net2}"),
            Some((
                "bus_label".to_string(),
                vec!["net1".to_string(), "net2".to_string()]
            ))
        );

        // ::ParsesSuperscriptInGroupBusPrefix
        assert_eq!(
            NetSettings::parse_bus_group("bus_^{label}{net1 net2}"),
            Some((
                "bus_label".to_string(),
                vec!["net1".to_string(), "net2".to_string()]
            ))
        );

        // ::ParsesSubscriptInGroupBusPrefix
        assert_eq!(
            NetSettings::parse_bus_group("bus__{label}{net1 net2}"),
            Some((
                "bus_label".to_string(),
                vec!["net1".to_string(), "net2".to_string()]
            ))
        );
    }

    #[test]
    fn wildcard_anchored_matcher_matches_whole_names() {
        assert!(wildcard_anchored_matches("/IN?", "/IN5"));
        assert!(wildcard_anchored_matches("*CLK*", "/SYS_CLK_A"));
        assert!(!wildcard_anchored_matches("/IN", "/IN5"));
        assert!(wildcard_anchored_matches("/D[1]", "/D[1]"));
    }
}
