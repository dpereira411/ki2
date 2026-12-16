// Upstream analogue: eeschema/sch_connection.cpp

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct LiveProjectBusMember {
    pub(super) net_code: usize,
    pub(super) name: String,
    pub(super) local_name: String,
    pub(super) full_local_name: String,
    pub(super) vector_index: Option<usize>,
    pub(super) kind: ReducedBusMemberKind,
    pub(super) members: Vec<LiveProjectBusMemberHandle>,
}

pub(super) type LiveProjectBusMemberHandle = Rc<RefCell<LiveProjectBusMember>>;

pub(super) fn live_bus_member_handle_id(handle: &LiveProjectBusMemberHandle) -> usize {
    Rc::as_ptr(handle) as usize
}

pub(super) fn live_bus_member_handle_snapshot(handle: &LiveProjectBusMemberHandle) -> ReducedBusMember {
    handle.borrow().snapshot()
}

pub(super) fn live_bus_member_handles_eq(
    left: &LiveProjectBusMemberHandle,
    right: &LiveProjectBusMemberHandle,
) -> bool {
    // Identical allocations snapshot identically; skip the clone.
    if Rc::ptr_eq(left, right) {
        return true;
    }
    // Snapshot equality requires every scalar field to match, so
    // reject on those first: the snapshot clones the whole member
    // tree recursively and dominated mismatching comparisons.
    let scalars_match = {
        let left = left.borrow();
        let right = right.borrow();
        left.net_code == right.net_code
            && left.name == right.name
            && left.local_name == right.local_name
            && left.full_local_name == right.full_local_name
            && left.vector_index == right.vector_index
            && left.kind == right.kind
    };
    if !scalars_match {
        return false;
    }
    // Snapshot members are the live member snapshots in order;
    // recurse pairwise live instead of cloning both subtrees.
    let (left_members, right_members) = {
        let left = left.borrow();
        let right = right.borrow();
        (left.members.clone(), right.members.clone())
    };
    left_members.len() == right_members.len()
        && left_members
            .iter()
            .zip(right_members.iter())
            .all(|(l, r)| live_bus_member_handles_eq(l, r))
}

pub(super) fn live_bus_member_handles_cmp(
    left: &LiveProjectBusMemberHandle,
    right: &LiveProjectBusMemberHandle,
) -> Ordering {
    if Rc::ptr_eq(left, right) {
        return Ordering::Equal;
    }
    // Same field order as the derived snapshot Ord (net_code, name,
    // local_name, full_local_name, vector_index, kind, members), but
    // compared live: scalars decide most comparisons without cloning
    // either member tree, and members recurse pairwise.
    let scalar_cmp = {
        let left = left.borrow();
        let right = right.borrow();
        left.net_code
            .cmp(&right.net_code)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.local_name.cmp(&right.local_name))
            .then_with(|| left.full_local_name.cmp(&right.full_local_name))
            .then_with(|| left.vector_index.cmp(&right.vector_index))
            .then_with(|| left.kind.cmp(&right.kind))
    };
    if scalar_cmp != Ordering::Equal {
        return scalar_cmp;
    }
    let (left_members, right_members) = {
        let left = left.borrow();
        let right = right.borrow();
        (left.members.clone(), right.members.clone())
    };
    for (left_member, right_member) in left_members.iter().zip(right_members.iter()) {
        let member_cmp = live_bus_member_handles_cmp(left_member, right_member);
        if member_cmp != Ordering::Equal {
            return member_cmp;
        }
    }
    left_members.len().cmp(&right_members.len())
}

pub(super) fn live_bus_member_handles_clone_eq(
    target: &[LiveProjectBusMemberHandle],
    source: &[LiveProjectBusMemberHandle],
) -> bool {
    if target.len() != source.len() {
        return false;
    }

    target
        .iter()
        .zip(source.iter())
        .all(|(target, source)| live_bus_member_handle_clone_eq(target, source))
}

pub(super) fn live_bus_member_handle_clone_eq(
    target: &LiveProjectBusMemberHandle,
    source: &LiveProjectBusMemberHandle,
) -> bool {
    if Rc::ptr_eq(target, source) {
        return true;
    }

    live_bus_member_clone_eq(&target.borrow(), &source.borrow())
}

pub(super) fn reduced_bus_members_into_live_handles(
    members: Vec<ReducedBusMember>,
) -> Vec<LiveProjectBusMemberHandle> {
    members
        .into_iter()
        .map(|member| Rc::new(RefCell::new(member.into())))
        .collect()
}

pub(super) fn live_bus_member_handles_to_snapshots(
    members: &[LiveProjectBusMemberHandle],
) -> Vec<ReducedBusMember> {
    members
        .iter()
        .map(live_bus_member_handle_snapshot)
        .collect()
}

// Project each live member into a fresh reduced member (empty
// existing local/vector/members, so projection copies every field
// verbatim, exactly as snapshot() does) without snapshot cloning.
pub(super) fn live_bus_members_project_fresh(
    members: &[LiveProjectBusMemberHandle],
) -> Vec<ReducedBusMember> {
    members
        .iter()
        .map(|member| {
            let member = member.borrow();
            let mut target = ReducedBusMember {
                net_code: 0,
                name: String::new(),
                local_name: String::new(),
                full_local_name: String::new(),
                vector_index: None,
                kind: member.kind.clone(),
                members: Vec::new(),
            };
            member.project_onto_reduced(&mut target);
            target
        })
        .collect()
}

// Live-owner form of reduced_bus_member_full_local_names: same
// recursion (Bus-kind members recurse, leaves contribute their
// full_local_name) without projecting member-tree snapshots.
pub(super) fn live_bus_member_full_local_names(members: &[LiveProjectBusMemberHandle]) -> Vec<String> {
    fn collect(members: &[LiveProjectBusMemberHandle], names: &mut Vec<String>) {
        for member in members {
            let member = member.borrow();
            if member.kind == ReducedBusMemberKind::Bus {
                collect(&member.members, names);
            } else {
                names.push(member.full_local_name.clone());
            }
        }
    }

    let mut names = Vec::new();
    collect(members, &mut names);
    names
}

impl From<ReducedBusMember> for LiveProjectBusMember {
    fn from(member: ReducedBusMember) -> Self {
        Self {
            net_code: member.net_code,
            name: member.name,
            local_name: member.local_name,
            full_local_name: member.full_local_name,
            vector_index: member.vector_index,
            kind: member.kind,
            members: reduced_bus_members_into_live_handles(member.members),
        }
    }
}

impl LiveProjectBusMember {
    pub(super) fn snapshot(&self) -> ReducedBusMember {
        ReducedBusMember {
            net_code: self.net_code,
            name: self.name.clone(),
            local_name: self.local_name.clone(),
            full_local_name: self.full_local_name.clone(),
            vector_index: self.vector_index,
            kind: self.kind.clone(),
            members: live_bus_member_handles_to_snapshots(&self.members),
        }
    }

    // Upstream parity: local bus-member-owner analogue for the reduced projection boundary after
    // live graph mutation. Consumers still read reduced member trees, but the shared live
    // bus-member owner now projects itself onto that boundary instead of leaving reduced member
    // cloning in a free helper outside the owner graph.
    pub(super) fn project_onto_reduced(&self, target: &mut ReducedBusMember) {
        let existing_vector_index = target.vector_index;

        target.net_code = self.net_code;
        target.name = self.name.clone();
        if target.local_name.is_empty() {
            target.local_name = self.local_name.clone();
        }
        target.full_local_name = self.full_local_name.clone();
        if existing_vector_index.is_some() {
            target.vector_index = existing_vector_index;
        } else {
            target.vector_index = self.vector_index;
        }
        target.kind = self.kind.clone();

        if matches!(target.kind, ReducedBusMemberKind::Bus)
            && matches!(self.kind, ReducedBusMemberKind::Bus)
        {
            let existing_members = target.members.clone();
            if existing_members.is_empty() {
                target.members = live_bus_members_project_fresh(&self.members);
            } else {
                target.members = existing_members;

                let clone_limit = target.members.len().min(self.members.len());
                for index in 0..clone_limit {
                    self.members[index]
                        .borrow()
                        .project_onto_reduced(&mut target.members[index]);
                }

                if target.members.len() > self.members.len() {
                    target.members.truncate(self.members.len());
                } else if target.members.len() < self.members.len() {
                    target.members.extend(live_bus_members_project_fresh(
                        &self.members[target.members.len()..],
                    ));
                }
            }
        } else {
            target.members = live_bus_members_project_fresh(&self.members);
        }
    }

    // Upstream parity: local live bus-member analogue for the exercised recursive member matching
    // KiCad performs through `SCH_CONNECTION` member trees. This still walks reduced live member
    // owners instead of a fuller live connection/member graph, but the recursion now belongs to
    // the member owner instead of free helper functions around the owner graph.
    pub(super) fn matches_live_member(&self, search: &LiveProjectBusMember) -> bool {
        if let Some(search_index) = search.vector_index {
            if self.vector_index == Some(search_index) {
                return true;
            }
        }

        false
    }

    pub(super) fn matches_connection_member(&self, search: &LiveProjectConnection) -> bool {
        self.kind != ReducedBusMemberKind::Bus && self.local_name == search.local_name
    }

    // upstream: CONNECTION_GRAPH::matchBusMember vector-bus branch with SCH_CONNECTION search
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: derives vector index from reduced connection text because the connection
    // carrier does not yet store SCH_CONNECTION::VectorIndex()
    // local_only_reason: current live connection owner lacks explicit vector-index state
    // replaced_by: full SCH_CONNECTION analogue with stored VectorIndex()
    // remove_when: live connection matching reads VectorIndex() directly
    pub(super) fn matches_connection_vector_member(&self, search: &LiveProjectConnection) -> bool {
        if let Some(search_index) = reduced_connection_vector_index_guess(search) {
            return self.vector_index == Some(search_index);
        }

        false
    }

    // upstream: CONNECTION_GRAPH::matchBusMember group-bus non-vector member branch
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: compares reduced live bus-member payloads instead of full SCH_CONNECTIONs
    // local_only_reason: current live graph stores reduced bus-member owners
    // replaced_by: full SCH_CONNECTION member tree owned by the live graph
    // remove_when: live bus member matching runs directly on SCH_CONNECTION analogues
    pub(super) fn matches_group_member(&self, search: &LiveProjectBusMember) -> bool {
        self.kind != ReducedBusMemberKind::Bus && self.local_name == search.local_name
    }

    // upstream: CONNECTION_GRAPH::matchBusMember group-bus nested-vector branch
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: direct nested-vector scan on reduced live bus-member payloads
    // local_only_reason: current live graph stores reduced bus-member owners
    // replaced_by: full SCH_CONNECTION member tree owned by the live graph
    // remove_when: live bus member matching runs directly on SCH_CONNECTION analogues
    pub(super) fn find_group_vector_member_live(
        &self,
        search: &LiveProjectBusMember,
    ) -> Option<LiveProjectBusMemberHandle> {
        for member in &self.members {
            let member_ref = member.borrow();
            if member_ref.matches_group_member(search) {
                return Some(member.clone());
            }
        }

        None
    }

    // upstream: CONNECTION_GRAPH::matchBusMember group-bus nested-vector branch
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: searches with a reduced live connection payload instead of SCH_CONNECTION*
    // local_only_reason: secondary-driver retry still projects drivers to reduced connection owners
    // replaced_by: full SCH_CONNECTION member tree owned by the live graph
    // remove_when: live bus member matching runs directly on SCH_CONNECTION analogues
    pub(super) fn find_group_vector_connection_member_live(
        &self,
        search: &LiveProjectConnection,
    ) -> Option<LiveProjectBusMemberHandle> {
        for member in &self.members {
            let member_ref = member.borrow();
            if member_ref.matches_connection_member(search) {
                return Some(member.clone());
            }
        }

        None
    }

    pub(super) fn find_descendant_live(
        &self,
        search: &LiveProjectBusMember,
    ) -> Option<LiveProjectBusMemberHandle> {
        for member in &self.members {
            let member_ref = member.borrow();
            if member_ref.matches_live_member(search) {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                if let Some(found) = member_ref.find_descendant_live(search) {
                    return Some(found);
                }
            }
        }

        None
    }

    pub(super) fn find_descendant_for_connection(
        &self,
        search: &LiveProjectConnection,
    ) -> Option<LiveProjectBusMemberHandle> {
        for member in &self.members {
            let member_ref = member.borrow();
            if member_ref.matches_connection_member(search) {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                if let Some(found) = member_ref.find_descendant_for_connection(search) {
                    return Some(found);
                }
            }
        }

        None
    }

    pub(super) fn find_descendant_mut_live(
        &mut self,
        search: &LiveProjectBusMember,
    ) -> Option<LiveProjectBusMemberHandle> {
        for member in &self.members {
            let member_ref = member.borrow();
            if member_ref.matches_live_member(search) {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                drop(member_ref);
                if let Some(found) = member.borrow_mut().find_descendant_mut_live(search) {
                    return Some(found);
                }
            }
        }

        None
    }
}

// upstream: SCH_CONNECTION::VectorIndex() as consumed by CONNECTION_GRAPH::matchBusMember
// parity_status: partial
// local_kind: local-only-transitional
// divergence: extracts trailing digits from reduced connection names instead of reading stored
// vector-index state
// local_only_reason: current live connection owner lacks explicit vector-index state
// replaced_by: full SCH_CONNECTION analogue with stored VectorIndex()
// remove_when: live connection matching reads VectorIndex() directly
pub(super) fn reduced_connection_vector_index_guess(connection: &LiveProjectConnection) -> Option<usize> {
    fn trailing_digits(value: &str) -> Option<usize> {
        let digits = value
            .chars()
            .rev()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>();
        if digits.is_empty() {
            return None;
        }
        digits.chars().rev().collect::<String>().parse().ok()
    }

    trailing_digits(&connection.local_name).or_else(|| trailing_digits(&connection.name))
}

pub(super) fn reduced_live_bus_members_from_label_text(
    text: &str,
    local_prefix: &str,
) -> Vec<LiveProjectBusMemberHandle> {
    if let Some(members) = reduced_bus_vector_members(text) {
        return members
            .into_iter()
            .enumerate()
            .map(|(index, member)| {
                Rc::new(RefCell::new(LiveProjectBusMember {
                    net_code: 0,
                    name: member.clone(),
                    local_name: format!("{local_prefix}{member}"),
                    full_local_name: format!("{local_prefix}{member}"),
                    vector_index: Some(index),
                    kind: ReducedBusMemberKind::Net,
                    members: Vec::new(),
                }))
            })
            .collect();
    }

    if let Some(inner) = text
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
    {
        return split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| reduced_live_bus_members_from_label_text(&member, local_prefix))
            .collect();
    }

    if let Some((prefix, suffix)) = text.split_once('{')
        && let Some(inner) = suffix.strip_suffix('}')
    {
        let child_prefix = if prefix.is_empty() {
            local_prefix.to_string()
        } else {
            format!("{local_prefix}{prefix}.")
        };

        return split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| reduced_live_bus_members_from_label_text(&member, &child_prefix))
            .collect();
    }

    let local_name = format!("{local_prefix}{text}");
    vec![Rc::new(RefCell::new(LiveProjectBusMember {
        net_code: 0,
        name: text.to_string(),
        local_name: local_name.clone(),
        full_local_name: local_name,
        vector_index: None,
        kind: ReducedBusMemberKind::Net,
        members: Vec::new(),
    }))]
}

// upstream: CONNECTION_GRAPH::propagateToNeighbors same-parent bus preservation branch
// parity_status: partial
// local_kind: local-only-transitional
// divergence: still builds a reduced live connection instead of a mutable `SCH_CONNECTION`, but
// now also materializes direct vector/group members like `ConfigureFromLabel()` instead of only
// inferring the top-level type from punctuation
// local_only_reason: current propagation still carries reduced connection fields rather than a
// full mutable SCH_CONNECTION object
// replaced_by: live SCH_CONNECTION analogue with ConfigureFromLabel semantics
// remove_when: bus-neighbor propagation owns real SCH_CONNECTION objects
pub(super) fn reduced_live_net_connection_from_label_name(
    name: &str,
    sheet_instance_path: &str,
) -> LiveProjectConnection {
    let local_name = name.rsplit('/').next().unwrap_or(name).to_string();
    let connection_type = if local_name.is_empty() {
        ReducedProjectConnectionType::None
    } else if local_name.contains('{') || local_name.contains('}') {
        ReducedProjectConnectionType::BusGroup
    } else if local_name.contains('[') || local_name.contains(']') {
        ReducedProjectConnectionType::Bus
    } else {
        ReducedProjectConnectionType::Net
    };
    LiveProjectConnection {
        net_code: 0,
        connection_type,
        name: name.to_string(),
        local_name: local_name.clone(),
        full_local_name: name.to_string(),
        sheet_instance_path: sheet_instance_path.to_string(),
        members: reduced_live_bus_members_from_label_text(&local_name, ""),
    }
}

pub(super) fn live_bus_member_clone_eq(target: &LiveProjectBusMember, source: &LiveProjectBusMember) -> bool {
    if target.net_code != source.net_code
        || target.name != source.name
        || target.full_local_name != source.full_local_name
        || target.kind != source.kind
    {
        return false;
    }

    if target.local_name.is_empty() && target.local_name != source.local_name {
        return false;
    }

    if target.vector_index.is_none() && target.vector_index != source.vector_index {
        return false;
    }

    if matches!(target.kind, ReducedBusMemberKind::Bus)
        && matches!(source.kind, ReducedBusMemberKind::Bus)
    {
        if target.members.is_empty() {
            live_bus_member_handles_clone_eq(&target.members, &source.members)
        } else {
            target.members.len() == source.members.len()
                && target.members.iter().zip(source.members.iter()).all(
                    |(target_member, source_member)| {
                        live_bus_member_handle_clone_eq(target_member, source_member)
                    },
                )
        }
    } else {
        live_bus_member_handles_clone_eq(&target.members, &source.members)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct LiveProjectConnection {
    pub(super) net_code: usize,
    pub(super) connection_type: ReducedProjectConnectionType,
    pub(super) name: String,
    pub(super) local_name: String,
    pub(super) full_local_name: String,
    pub(super) sheet_instance_path: String,
    pub(super) members: Vec<LiveProjectBusMemberHandle>,
}

pub(super) type LiveProjectConnectionHandle = Rc<RefCell<LiveProjectConnection>>;

impl From<ReducedProjectConnection> for LiveProjectConnection {
    fn from(connection: ReducedProjectConnection) -> Self {
        Self {
            net_code: connection.net_code,
            connection_type: connection.connection_type,
            name: connection.name,
            local_name: connection.local_name,
            full_local_name: connection.full_local_name,
            sheet_instance_path: connection.sheet_instance_path,
            members: reduced_bus_members_into_live_handles(connection.members),
        }
    }
}

impl LiveProjectConnection {
    // Upstream parity: local live-owner bridge toward `SCH_CONNECTION::Clone()` on the shared live
    // graph. This still mutates a reduced local connection carrier instead of a full live
    // `SCH_CONNECTION`, but the active graph now routes live-to-live connection cloning through
    // the connection owner itself instead of open-coding field updates at each call site.
    // Owner-specific shown-text preservation for net connections now lives on item owners instead
    // of this shared connection clone, while bus clones still preserve existing local/member
    // identity on the shared owner.
    pub(super) fn clone_from_live_connection(&mut self, source: &LiveProjectConnection) {

        self.net_code = source.net_code;
        self.connection_type = source.connection_type;
        self.name = source.name.clone();
        if matches!(
            self.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) {
            if self.local_name.is_empty() {
                self.local_name = source.local_name.clone();
            }
        } else {
            self.local_name = source.local_name.clone();
        }
        self.full_local_name = source.full_local_name.clone();
        self.sheet_instance_path = source.sheet_instance_path.clone();

        if matches!(
            self.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) && matches!(
            source.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) {
            let existing_members = self.members.clone();
            if existing_members.is_empty() {
                self.members = source.members.clone();
            } else {
                self.members = existing_members;

                if self.connection_type == ReducedProjectConnectionType::BusGroup {
                    // SCH_CONNECTION::Clone keeps group membership and matches
                    // each existing member by local name. Vectors use position.
                    for target in &self.members {
                        if let Some(source_member) =
                            group_member_by_local_name(target, &self.local_name, source)
                        {
                            clone_live_bus_member_handle_into_live_bus_member_handle(
                                target,
                                source_member,
                            );
                        }
                    }
                    return;
                }

                let clone_limit = self.members.len().min(source.members.len());
                for index in 0..clone_limit {
                    clone_live_bus_member_handle_into_live_bus_member_handle(
                        &self.members[index],
                        &source.members[index],
                    );
                }

                if self.members.len() > source.members.len() {
                    self.members.truncate(source.members.len());
                } else if self.members.len() < source.members.len() {
                    self.members
                        .extend(source.members[self.members.len()..].iter().cloned());
                }
            }
        } else {
            self.members = source.members.clone();
        }
    }

    // Upstream parity: local live-owner bridge toward the common
    // `SCH_CONNECTION::Clone()` + dirty-recache call sites in `CONNECTION_GRAPH`. This still
    // compares reduced live connection payloads instead of full KiCad `SCH_CONNECTION` objects,
    // but the connection owner now decides whether cloning would mutate its state so
    // `CONNECTION_SUBGRAPH` propagation stops carrying a parallel clone-equality policy.
    pub(super) fn clone_from_live_connection_if_changed(&mut self, source: &LiveProjectConnection) -> bool {
        if live_connection_clone_eq(self, source) {
            return false;
        }

        self.clone_from_live_connection(source);
        true
    }

    // Upstream parity: local live-owner bridge toward cloning one propagated bus member into an
    // attached `SCH_CONNECTION`. This keeps the exercised bus-member-to-connection mutation on the
    // connection owner instead of open-coding it at each propagation site.
    pub(super) fn clone_from_live_bus_member(
        &mut self,
        source: &LiveProjectBusMember,
        sheet_instance_path: &str,
    ) {

        self.net_code = source.net_code;
        self.connection_type = match source.kind {
            ReducedBusMemberKind::Net => ReducedProjectConnectionType::Net,
            ReducedBusMemberKind::Bus => ReducedProjectConnectionType::Bus,
        };
        self.name = source.full_local_name.clone();
        if self.local_name.is_empty() {
            self.local_name = source.local_name.clone();
        }
        self.full_local_name = source.full_local_name.clone();
        self.sheet_instance_path = sheet_instance_path.to_string();

        if matches!(
            self.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) && matches!(source.kind, ReducedBusMemberKind::Bus)
        {
            let existing_members = self.members.clone();
            if existing_members.is_empty() {
                self.members = source.members.clone();
            } else {
                self.members = existing_members;

                let clone_limit = self.members.len().min(source.members.len());
                for index in 0..clone_limit {
                    clone_live_bus_member_handle_into_live_bus_member_handle(
                        &self.members[index],
                        &source.members[index],
                    );
                }

                if self.members.len() > source.members.len() {
                    self.members.truncate(source.members.len());
                } else if self.members.len() < source.members.len() {
                    self.members
                        .extend(source.members[self.members.len()..].iter().cloned());
                }
            }
        } else {
            self.members = source.members.clone();
        }
    }

    // Upstream parity: local live-owner bridge toward the exercised
    // `CONNECTION_SUBGRAPH::UpdateItemConnections()` no-connect rename branch. This keeps the
    // `Net-(` -> `unconnected-(` rename on the shared live connection owner instead of mutating
    // the three name fields separately at each call site.
    pub(super) fn force_no_connect_name(&mut self, pin: Option<&LiveReducedBasePinPayload>) {
        let rename = |name: &str| reduced_force_no_connect_net_name(name, pin);
        self.name = rename(&self.name);
        self.local_name = rename(&self.local_name);
        self.full_local_name = rename(&self.full_local_name);
    }

    // Upstream parity: local connection-owner analogue for the exercised bus-member lookup paths
    // inside live graph propagation. This still walks reduced live member owners instead of a
    // fuller `SCH_CONNECTION` object graph, but active callers now ask the connection owner for
    // member matches instead of reaching through raw `.members` vectors.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn find_member_live(
        &self,
        search: &LiveProjectBusMember,
    ) -> Option<LiveProjectBusMemberHandle> {
        let vector_bus = self.connection_type == ReducedProjectConnectionType::Bus
            && live_bus_members_have_vector_indexes(&self.members);
        for member in &self.members {
            let member_ref = member.borrow();
            let matches = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                member_ref.matches_group_member(search)
            } else if vector_bus {
                member_ref.matches_live_member(search)
            } else {
                member_ref.matches_group_member(search)
            };
            if matches {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                let found = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                    member_ref.find_group_vector_member_live(search)
                } else if vector_bus {
                    member_ref.find_descendant_live(search)
                } else {
                    member_ref.find_group_vector_member_live(search)
                };
                if let Some(found) = found {
                    return Some(found);
                }
            }
        }

        None
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn find_member_for_connection(
        &self,
        search: &LiveProjectConnection,
    ) -> Option<LiveProjectBusMemberHandle> {
        let vector_bus = self.connection_type == ReducedProjectConnectionType::Bus
            && live_bus_members_have_vector_indexes(&self.members);
        for member in &self.members {
            let member_ref = member.borrow();
            let matches = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                member_ref.matches_connection_member(search)
            } else if vector_bus {
                member_ref.matches_connection_vector_member(search)
            } else {
                member_ref.matches_connection_member(search)
            };
            if matches {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                let found = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                    member_ref.find_group_vector_connection_member_live(search)
                } else if vector_bus {
                    member_ref.find_descendant_for_connection(search)
                } else {
                    member_ref.find_group_vector_connection_member_live(search)
                };
                if let Some(found) = found {
                    return Some(found);
                }
            }
        }

        None
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn find_member_mut_live(
        &mut self,
        search: &LiveProjectBusMember,
    ) -> Option<LiveProjectBusMemberHandle> {
        let vector_bus = self.connection_type == ReducedProjectConnectionType::Bus
            && live_bus_members_have_vector_indexes(&self.members);
        for member in &self.members {
            let member_ref = member.borrow();
            let matches = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                member_ref.matches_group_member(search)
            } else if vector_bus {
                member_ref.matches_live_member(search)
            } else {
                member_ref.matches_group_member(search)
            };
            if matches {
                return Some(member.clone());
            }

            if member_ref.kind == ReducedBusMemberKind::Bus {
                drop(member_ref);
                let found = if self.connection_type == ReducedProjectConnectionType::BusGroup {
                    member.borrow().find_group_vector_member_live(search)
                } else if vector_bus {
                    member.borrow_mut().find_descendant_mut_live(search)
                } else {
                    member.borrow().find_group_vector_member_live(search)
                };
                if let Some(found) = found {
                    return Some(found);
                }
            }
        }

        None
    }

    pub(super) fn snapshot(&self) -> ReducedProjectConnection {
        ReducedProjectConnection {
            net_code: self.net_code,
            connection_type: self.connection_type,
            name: self.name.clone(),
            local_name: self.local_name.clone(),
            full_local_name: self.full_local_name.clone(),
            sheet_instance_path: self.sheet_instance_path.clone(),
            members: live_bus_member_handles_to_snapshots(&self.members),
        }
    }

    // Upstream parity: local connection-owner analogue for the reduced projection boundary after
    // live graph mutation. Consumers still read reduced connections, but the shared live
    // connection owner now projects itself onto that boundary instead of leaving reduced
    // connection cloning in a free helper outside the owner graph.
    pub(super) fn project_onto_reduced(&self, target: &mut ReducedProjectConnection) {

        target.net_code = self.net_code;
        target.connection_type = self.connection_type;
        target.name = self.name.clone();
        if target.local_name.is_empty() {
            target.local_name = self.local_name.clone();
        }
        target.full_local_name = self.full_local_name.clone();
        target.sheet_instance_path = self.sheet_instance_path.clone();

        if matches!(
            target.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) && matches!(
            self.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        ) {
            let existing_members = target.members.clone();
            if existing_members.is_empty() {
                target.members = live_bus_members_project_fresh(&self.members);
            } else {
                target.members = existing_members;

                let clone_limit = target.members.len().min(self.members.len());
                for index in 0..clone_limit {
                    self.members[index]
                        .borrow()
                        .project_onto_reduced(&mut target.members[index]);
                }

                if target.members.len() > self.members.len() {
                    target.members.truncate(self.members.len());
                } else if target.members.len() < self.members.len() {
                    target.members.extend(live_bus_members_project_fresh(
                        &self.members[target.members.len()..],
                    ));
                }
            }
        } else {
            target.members = live_bus_members_project_fresh(&self.members);
        }
    }
}

pub(super) fn live_bus_members_have_vector_indexes(members: &[LiveProjectBusMemberHandle]) -> bool {
    members.iter().any(|member| {
        let member = member.borrow();
        member.vector_index.is_some() || live_bus_members_have_vector_indexes(&member.members)
    })
}

pub(super) fn group_member_by_local_name<'a>(
    target: &LiveProjectBusMemberHandle,
    target_group: &str,
    source: &'a LiveProjectConnection,
) -> Option<&'a LiveProjectBusMemberHandle> {
    fn member_name<'a>(local_name: &'a str, group: &str) -> &'a str {
        group
            .split_once('{')
            .and_then(|(prefix, _)| local_name.strip_prefix(prefix)?.strip_prefix('.'))
            .unwrap_or(local_name)
    }

    // The reduced carrier includes the group prefix in local names, while
    // SCH_CONNECTION stores it separately.
    let target = target.borrow();
    let target_name = member_name(&target.local_name, target_group);
    source
        .members
        .iter()
        .find(|member| member_name(&member.borrow().local_name, &source.local_name) == target_name)
}

pub(super) fn live_connection_clone_eq(
    target: &LiveProjectConnection,
    source: &LiveProjectConnection,
) -> bool {
    if target.net_code != source.net_code
        || target.connection_type != source.connection_type
        || target.name != source.name
        || target.full_local_name != source.full_local_name
        || target.sheet_instance_path != source.sheet_instance_path
    {
        return false;
    }

    if target.local_name.is_empty() && target.local_name != source.local_name {
        return false;
    }

    if matches!(
        target.connection_type,
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
    ) && matches!(
        source.connection_type,
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
    ) {
        if target.members.is_empty() {
            live_bus_member_handles_clone_eq(&target.members, &source.members)
        } else if target.connection_type == ReducedProjectConnectionType::BusGroup {
            target.members.iter().all(|member| {
                group_member_by_local_name(member, &target.local_name, source).is_none_or(
                    |source_member| live_bus_member_handle_clone_eq(member, source_member),
                )
            })
        } else {
            target.members.len() == source.members.len()
                && target.members.iter().zip(source.members.iter()).all(
                    |(target_member, source_member)| {
                        live_bus_member_handle_clone_eq(target_member, source_member)
                    },
                )
        }
    } else {
        live_bus_member_handles_clone_eq(&target.members, &source.members)
    }
}

pub(super) fn clone_live_connection_owner_into_live_bus_member(
    target: &mut LiveProjectBusMember,
    source: &LiveProjectConnection,
) {
    let existing_vector_index = target.vector_index;

    target.net_code = source.net_code;
    target.name = source.name.clone();
    if target.local_name.is_empty() {
        target.local_name = source.local_name.clone();
    }
    target.full_local_name = source.full_local_name.clone();
    if existing_vector_index.is_some() {
        target.vector_index = existing_vector_index;
    }
    target.kind = match source.connection_type {
        ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup => {
            ReducedBusMemberKind::Bus
        }
        _ => ReducedBusMemberKind::Net,
    };

    if matches!(target.kind, ReducedBusMemberKind::Bus)
        && matches!(
            source.connection_type,
            ReducedProjectConnectionType::Bus | ReducedProjectConnectionType::BusGroup
        )
    {
        let existing_members = target.members.clone();
        if existing_members.is_empty() {
            target.members = source.members.clone();
        } else {
            target.members = existing_members;

            let clone_limit = target.members.len().min(source.members.len());
            for index in 0..clone_limit {
                clone_live_bus_member_handle_into_live_bus_member_handle(
                    &target.members[index],
                    &source.members[index],
                );
            }

            if target.members.len() > source.members.len() {
                target.members.truncate(source.members.len());
            } else if target.members.len() < source.members.len() {
                target
                    .members
                    .extend(source.members[target.members.len()..].iter().cloned());
            }
        }
    } else {
        target.members = source.members.clone();
    }
}

pub(super) fn clone_live_connection_owner_into_live_connection_owner(
    target: &mut LiveProjectConnection,
    source: &LiveProjectConnection,
) {
    target.clone_from_live_connection(source);
}

pub(super) fn clone_live_connection_owner_into_live_connection_owner_if_changed(
    target: &mut LiveProjectConnection,
    source: &LiveProjectConnection,
) -> bool {
    target.clone_from_live_connection_if_changed(source)
}

pub(super) fn clone_live_connection_handle_from_handle_if_changed(
    target: &LiveProjectConnectionHandle,
    source: &LiveProjectConnectionHandle,
) -> bool {
    if Rc::ptr_eq(target, source) {
        return false;
    }

    clone_live_connection_owner_into_live_connection_owner_if_changed(
        &mut target.borrow_mut(),
        &source.borrow(),
    )
}

#[cfg(test)]
pub(super) fn clone_reduced_connection_into_live_connection_owner(
    target: &mut LiveProjectConnection,
    source: &ReducedProjectConnection,
) {
    let source = LiveProjectConnection::from(source.clone());
    target.clone_from_live_connection(&source);
}

// Upstream parity: reduced local analogue for the per-pin `SCH_CONNECTION::Clone()` behavior the
// live graph needs after a chosen driver changes. This still operates on the reduced local
// connection carrier, but the live base-pin owner now decides whether pin-local text is preserved
// instead of re-deriving that choice from connection strings at every clone site. Remaining
// divergence is the still-missing fuller live pin object and item-owned `SCH_CONNECTION` cache.
pub(super) fn clone_live_connection_owner_into_live_base_pin_connection_owner(
    target: &mut LiveProjectConnection,
    source: &LiveProjectConnection,
    preserved_local_name: Option<&str>,
) {
    clone_live_connection_owner_into_live_connection_owner(target, source);

    if let Some(local_name) = preserved_local_name {
        target.local_name = local_name.to_string();
    }
}


pub(super) fn make_reduced_bus_member(
    text: &str,
    local_prefix: &str,
    sheet_prefix: &str,
    vector_index: Option<usize>,
    kind: ReducedBusMemberKind,
    members: Vec<ReducedBusMember>,
) -> ReducedBusMember {
    let local_name = format!("{local_prefix}{text}");

    ReducedBusMember {
        name: text.to_string(),
        net_code: 0,
        local_name: local_name.clone(),
        full_local_name: format!("{sheet_prefix}{local_name}"),
        vector_index,
        kind,
        members,
    }
}

pub(super) fn parse_reduced_bus_member_object(
    bus_aliases: &[crate::model::BusAlias],
    text: &str,
    local_prefix: &str,
    sheet_prefix: &str,
    active_aliases: &mut BTreeSet<String>,
) -> ReducedBusMember {
    if let Some(members) = reduced_bus_vector_members(text) {
        return make_reduced_bus_member(
            text,
            local_prefix,
            sheet_prefix,
            None,
            ReducedBusMemberKind::Bus,
            members
                .into_iter()
                .enumerate()
                .map(|(index, member)| {
                    make_reduced_bus_member(
                        &member,
                        local_prefix,
                        sheet_prefix,
                        Some(index),
                        ReducedBusMemberKind::Net,
                        Vec::new(),
                    )
                })
                .collect(),
        );
    }

    if let Some(inner) = text
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
    {
        let members = split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    &member,
                    local_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect::<Vec<_>>();

        return make_reduced_bus_member(
            text,
            local_prefix,
            sheet_prefix,
            None,
            ReducedBusMemberKind::Bus,
            members,
        );
    }

    if let Some((prefix, suffix)) = text.split_once('{')
        && let Some(inner) = suffix.strip_suffix('}')
    {
        let child_prefix = if prefix.is_empty() {
            local_prefix.to_string()
        } else {
            format!("{local_prefix}{prefix}.")
        };
        let members = split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    &member,
                    &child_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect::<Vec<_>>();

        return make_reduced_bus_member(
            text,
            local_prefix,
            sheet_prefix,
            None,
            ReducedBusMemberKind::Bus,
            members,
        );
    }

    make_reduced_bus_member(
        text,
        local_prefix,
        sheet_prefix,
        None,
        ReducedBusMemberKind::Net,
        Vec::new(),
    )
}

pub(super) fn expand_reduced_bus_member_entry(
    bus_aliases: &[crate::model::BusAlias],
    text: &str,
    local_prefix: &str,
    sheet_prefix: &str,
    active_aliases: &mut BTreeSet<String>,
) -> Vec<ReducedBusMember> {
    if let Some(alias) = bus_aliases
        .iter()
        .find(|alias| alias.name.eq_ignore_ascii_case(text))
    {
        let alias_key = alias.name.to_ascii_uppercase();

        if !active_aliases.insert(alias_key.clone()) {
            return vec![make_reduced_bus_member(
                text,
                local_prefix,
                sheet_prefix,
                None,
                ReducedBusMemberKind::Net,
                Vec::new(),
            )];
        }

        let members = alias
            .members
            .iter()
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    member,
                    local_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect::<Vec<_>>();

        active_aliases.remove(&alias_key);
        return members;
    }

    if text.contains(['[', ']', '{', '}']) {
        return vec![parse_reduced_bus_member_object(
            bus_aliases,
            text,
            local_prefix,
            sheet_prefix,
            active_aliases,
        )];
    }

    vec![make_reduced_bus_member(
        text,
        local_prefix,
        sheet_prefix,
        None,
        ReducedBusMemberKind::Net,
        Vec::new(),
    )]
}

pub(super) fn collect_reduced_bus_member_objects_with_aliases(
    bus_aliases: &[crate::model::BusAlias],
    text: &str,
    local_prefix: &str,
    sheet_prefix: &str,
    active_aliases: &mut BTreeSet<String>,
) -> Vec<ReducedBusMember> {
    if let Some(alias) = bus_aliases
        .iter()
        .find(|alias| alias.name.eq_ignore_ascii_case(text))
    {
        let alias_key = alias.name.to_ascii_uppercase();

        if !active_aliases.insert(alias_key.clone()) {
            return vec![make_reduced_bus_member(
                text,
                local_prefix,
                sheet_prefix,
                None,
                ReducedBusMemberKind::Net,
                Vec::new(),
            )];
        }

        let members = alias
            .members
            .iter()
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    member,
                    local_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect::<Vec<_>>();

        active_aliases.remove(&alias_key);
        return members;
    }

    if let Some(members) = reduced_bus_vector_members(text) {
        return members
            .into_iter()
            .enumerate()
            .map(|(index, member)| {
                make_reduced_bus_member(
                    &member,
                    local_prefix,
                    sheet_prefix,
                    Some(index),
                    ReducedBusMemberKind::Net,
                    Vec::new(),
                )
            })
            .collect();
    }

    if let Some(inner) = text
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
    {
        return split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    &member,
                    local_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect();
    }

    if let Some((prefix, suffix)) = text.split_once('{')
        && let Some(inner) = suffix.strip_suffix('}')
    {
        let child_prefix = if prefix.is_empty() {
            local_prefix.to_string()
        } else {
            format!("{local_prefix}{prefix}.")
        };

        return split_reduced_bus_group_members(inner)
            .into_iter()
            .filter(|member| !member.is_empty())
            .flat_map(|member| {
                expand_reduced_bus_member_entry(
                    bus_aliases,
                    &member,
                    &child_prefix,
                    sheet_prefix,
                    active_aliases,
                )
            })
            .collect();
    }

    expand_reduced_bus_member_entry(
        bus_aliases,
        text,
        local_prefix,
        sheet_prefix,
        active_aliases,
    )
}

pub(super) fn collect_reduced_bus_member_objects_inner(
    schematic: &Schematic,
    text: &str,
    local_prefix: &str,
    sheet_prefix: &str,
    active_aliases: &mut BTreeSet<String>,
) -> Vec<ReducedBusMember> {
    collect_reduced_bus_member_objects_with_aliases(
        &schematic.screen.bus_aliases,
        text,
        local_prefix,
        sheet_prefix,
        active_aliases,
    )
}

// Upstream parity: reduced local analogue for the direct child objects KiCad exposes through
// `SCH_CONNECTION::Members()` after `ConfigureFromLabel()`. This is still narrower than a real
// `SCH_CONNECTION` tree because the Rust path builds from raw text plus aliases instead of cloned
// connection objects, but the shared graph owner now preserves member kind plus local/full-local
// naming instead of collapsing immediately to flat strings. Remaining divergence is fuller resolved
// `Name()` / `Clone()` ownership beyond this reduced member tree.
#[cfg(test)]
pub(crate) fn reduced_bus_member_objects(
    schematic: &Schematic,
    text: &str,
) -> Vec<ReducedBusMember> {
    collect_reduced_bus_member_objects_inner(schematic, text, "", "", &mut BTreeSet::new())
}

// Upstream parity: reduced local analogue for the member expansion KiCad exposes through
// `SCH_CONNECTION::Members()` after `ConfigureFromLabel()`. This is not a 1:1 member-object walk
// because the Rust tree still expands from raw text and bus aliases instead of live
// `SCH_CONNECTION` members. The shared connectivity owner now flattens from reduced member objects
// only at the comparison sites that still need name lists. Remaining divergence is fuller resolved
// member object ownership beyond this reduced tree.
pub(crate) fn reduced_bus_members(schematic: &Schematic, text: &str) -> Vec<String> {
    reduced_bus_members_inner(schematic, text, &mut BTreeSet::new())
}

// Upstream parity: reduced local analogue for the bus-superset ranking branch inside
// `CONNECTION_SUBGRAPH::ResolveDrivers()`. This is not a 1:1 `SCH_CONNECTION::IsSubsetOf()` call
// because the Rust tree still compares reduced member objects built from text instead of live
// connection objects, but it now compares direct shared member identities instead of reparsing
// flattened leaf strings at the driver-ranking site.
pub(super) fn reduced_bus_member_names_key(schematic: &Schematic, name: &str) -> Option<Vec<String>> {
    if !reduced_text_is_bus(schematic, name) {
        return None;
    }
    let members =
        collect_reduced_bus_member_objects_inner(schematic, name, "", "", &mut BTreeSet::new());
    if members.is_empty() {
        return None;
    }
    Some(
        members
            .iter()
            .map(|member| member.full_local_name.clone())
            .collect(),
    )
}

pub(super) fn reduced_bus_subset_cmp_keys(
    lhs: Option<&[String]>,
    rhs: Option<&[String]>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let (Some(lhs_member_names), Some(rhs_member_names)) = (lhs, rhs) else {
        return Ordering::Equal;
    };
    if lhs_member_names.is_empty() || rhs_member_names.is_empty() {
        return Ordering::Equal;
    }

    let lhs_is_subset = lhs_member_names
        .iter()
        .all(|member| rhs_member_names.contains(member));
    let rhs_is_subset = rhs_member_names
        .iter()
        .all(|member| lhs_member_names.contains(member));

    match (lhs_is_subset, rhs_is_subset) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn reduced_bus_subset_cmp(schematic: &Schematic, lhs: &str, rhs: &str) -> std::cmp::Ordering {
    let lhs_key = reduced_bus_member_names_key(schematic, lhs);
    let rhs_key = reduced_bus_member_names_key(schematic, rhs);
    reduced_bus_subset_cmp_keys(lhs_key.as_deref(), rhs_key.as_deref())
}

// upstream: SCH_SYMBOL::GetPins( &sheet ) projection used by connectivity consumers
// parity_status: partial
// local_kind: local-only-transitional
// divergence: returns reduced pin payloads from parsed library draw items instead of live SCH_PIN
// objects with initialized occurrence connections
// local_only_reason: keeps existing ERC/export projections working before live pin ownership lands
// replaced_by: live SCH_PIN inventory owned by the placed symbol and sheet occurrence
// remove_when: CONNECTION_GRAPH owns its occurrence-specific child pin identities
pub(crate) fn projected_symbol_pin_info(symbol: &Symbol) -> Vec<ProjectedSymbolPin> {
    projected_symbol_pin_info_for_unit(symbol, symbol.unit.unwrap_or(1))
}

// upstream: SCH_SYMBOL::GetPins( &sheet ) unit selection
// parity_status: partial
// local_kind: local-only-transitional
// divergence: resolves the occurrence unit from parsed instance records, then projects library
// draw items rather than asking the placed symbol for its live pin children
// local_only_reason: supplies occurrence-specific pin candidates to the cache builder
// replaced_by: live SCH_SYMBOL pin enumeration for the sheet path
// remove_when: placed symbols own materialized SCH_PIN children per occurrence
pub(crate) fn projected_symbol_pin_info_for_sheet(
    symbol: &Symbol,
    sheet_path: &LoadedSheetPath,
) -> Vec<ProjectedSymbolPin> {
    let unit = symbol
        .instances
        .iter()
        .find(|instance| instance.path == sheet_path.instance_path)
        .and_then(|instance| instance.unit)
        .or(symbol.unit)
        .unwrap_or(1);
    projected_symbol_pin_info_for_unit(symbol, unit)
}

// upstream: SCH_SYMBOL::GetPins( &sheet ) shared-unit/body-style selection
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses a flattened projection ordinal for child identity; it is not KiCad's SCH_PIN
// identity, and project pin alternates are resolved from parsed instance data
// local_only_reason: provides stable child slots for current parsed library pin payloads
// replaced_by: concrete SCH_PIN child identity
// remove_when: cache keys use live child pin handles
pub(super) fn projected_symbol_pin_info_for_unit(
    symbol: &Symbol,
    unit_number: i32,
) -> Vec<ProjectedSymbolPin> {
    projected_symbol_pin_info_with_unit(symbol, Some(unit_number))
}

// upstream: SCH_SYMBOL::GetPin( number ) used by CONNECTION_GRAPH::updateSymbolConnectivity()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects all body-style-compatible library pins in comparator order; placed child
// pins and their pointer-ordered duplicate-number binding remain unmodeled
// local_only_reason: explicit jumper groups call GetPin(number) without filtering the selected unit
// replaced_by: full SCH_SYMBOL pin vector with pointer identity
// remove_when: jumper-group connectivity uses the live SCH_SYMBOL::GetPin(number) owner
pub(super) fn projected_symbol_pin_info_all_units(symbol: &Symbol) -> Vec<ProjectedSymbolPin> {
    projected_symbol_pin_info_with_unit(symbol, None)
}

// upstream: SCH_SYMBOL::GetPins( &sheet ) and full SCH_SYMBOL pin-vector ordering
// parity_status: partial
// local_kind: local-only-transitional
// divergence: placed-pin binding is now live for embedded-library
//   symbols (parser SCH_SYMBOL::UpdatePins port records
//   bound_lib_pin_index at link time and this projection consumes it);
//   externally-resolved or hand-built symbols still recompute the same
//   binding here. Upstream binds duplicate numbers via
//   std::set<SCH_PIN*> pointer order (pinUuidMap.begin()); for fresh
//   parses allocation order equals serialized order, verified
//   differentially (reversed-uuid duplicate fixture: native ERC marker
//   UUID follows file order, matching the VecDeque pop-front binding).
// Pointer-vs-serialized divergence is only reachable via in-session GUI
// operations, not CLI load. The altPinDefs shape/type fallback is empty
// by construction on fresh load (see altPinMap note).
// local_only_reason: supplies both selected-unit pins and all-unit jumper lookup to the cache
// replaced_by: live SCH_PIN children owned by SCH_SYMBOL (binding landed;
//   occurrence connection ownership remains)
// remove_when: cache pin identity and jumper resolution use live symbol pin pointers
pub(super) fn projected_symbol_pin_info_with_unit(
    symbol: &Symbol,
    selected_unit: Option<i32>,
) -> Vec<ProjectedSymbolPin> {
    let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
        return Vec::new();
    };

    // upstream: SCH_SYMBOL::UpdatePins() body-style gate skips a library pin
    //   only when both the library pin and the placed symbol carry a nonzero
    //   body style that differs (0 = unspecified on either side)
    let body_style = symbol.body_style.unwrap_or(0);
    let mut library_pins = lib_symbol
        .units
        .iter()
        .filter(|unit| unit.body_style == 0 || body_style == 0 || unit.body_style == body_style)
        .flat_map(|unit| unit.draw_items.iter().filter(|item| item.kind == "pin"))
        .collect::<Vec<_>>();
    // LIB_SYMBOL::GetGraphicalPins() walks the library symbol's SCH_PIN_T list after
    // LIB_SYMBOL::AddDrawItem() sorts it using SCH_PIN::compare().
    library_pins.sort_by_cached_key(|pin| pin.kicad_pin_draw_order_key());

    // upstream: SCH_SYMBOL::UpdatePins() binding — when the parser bound
    //   placed pin children at link time (pins_bound), reuse that live
    //   binding (placed order = record order, then unbound library pins);
    //   hand-built or externally-resolved symbols fall back to the
    //   recompute below, which mirrors the same algorithm
    let live_bound: Option<(Vec<usize>, Vec<Option<usize>>)> = if symbol.pins_bound
        && (symbol.pins.is_empty()
            || symbol
                .pins
                .iter()
                .any(|pin| pin.bound_lib_pin_index.is_some()))
    {
        let mut seen = vec![false; library_pins.len()];
        let mut record_by_lib = vec![None; library_pins.len()];
        let mut order = Vec::new();
        let mut valid = true;
        for (record_index, pin) in symbol.pins.iter().enumerate() {
            if let Some(lib_index) = pin.bound_lib_pin_index {
                if lib_index >= library_pins.len() || seen[lib_index] {
                    valid = false;
                    break;
                }
                seen[lib_index] = true;
                record_by_lib[lib_index] = Some(record_index);
                order.push(lib_index);
            }
        }
        if valid {
            order.extend((0..library_pins.len()).filter(|index| !seen[*index]));
            Some((order, record_by_lib))
        } else {
            None
        }
    } else {
        None
    };
    let live_bound_order = live_bound.as_ref().map(|(order, _)| order.clone());
    let live_record_by_lib: Vec<Option<usize>> = live_bound
        .as_ref()
        .map(|(_, by_lib)| by_lib.clone())
        .unwrap_or_default();

    // SCH_SYMBOL::UpdatePins() keeps the placed symbol's existing m_pins order. It binds the
    // library pins to serialized child records by number, then reuses leftover records for
    // unmatched library pins before appending any remaining children.
    // Borrowed &str keys: same BTreeMap ordering as the former
    // owned String keys, without cloning each placed pin number.
    let mut placed_library_pin_indexes: Vec<usize> = if let Some(order) = live_bound_order {
        order
    } else {
    let mut available_symbol_pins = BTreeMap::<&str, VecDeque<usize>>::new();
    for (symbol_pin_index, symbol_pin) in symbol.pins.iter().enumerate() {
        available_symbol_pins
            .entry(symbol_pin.number.as_str())
            .or_default()
            .push_back(symbol_pin_index);
    }
    let mut assigned_symbol_pins = vec![None; library_pins.len()];
    // pop_first() on the former set of ALL symbol pin indexes minus
    // assigned ones yields remaining indexes in ascending order,
    // which this bool array + ascending scan reproduces exactly.
    let mut symbol_pin_assigned = vec![false; symbol.pins.len()];
    let mut unassigned_library_pins = Vec::new();
    for (library_pin_index, library_pin) in library_pins.iter().enumerate() {
        let assigned = library_pin
            .number
            .as_ref()
            .and_then(|number| available_symbol_pins.get_mut(number.as_str()))
            .and_then(VecDeque::pop_front);
        if let Some(symbol_pin_index) = assigned {
            assigned_symbol_pins[library_pin_index] = Some(symbol_pin_index);
            symbol_pin_assigned[symbol_pin_index] = true;
        } else {
            unassigned_library_pins.push(library_pin_index);
        }
    }
    let mut remaining_symbol_pins =
        (0..symbol.pins.len()).filter(|index| !symbol_pin_assigned[*index]);
    for library_pin_index in unassigned_library_pins {
        if let Some(symbol_pin_index) = remaining_symbol_pins.next() {
            assigned_symbol_pins[library_pin_index] = Some(symbol_pin_index);
        }
    }

    let mut placed_library_pin_indexes = vec![None; symbol.pins.len()];
    let mut appended_library_pin_indexes = Vec::new();
    for (library_pin_index, symbol_pin_index) in assigned_symbol_pins.into_iter().enumerate() {
        if let Some(symbol_pin_index) = symbol_pin_index {
            placed_library_pin_indexes[symbol_pin_index] = Some(library_pin_index);
        } else {
            appended_library_pin_indexes.push(library_pin_index);
        }
    }
    placed_library_pin_indexes
        .into_iter()
        .flatten()
        .chain(appended_library_pin_indexes)
        .collect::<Vec<_>>()
    };

    // upstream: SCH_SYMBOL::UpdatePins() altPinMap construction over m_pins
    let mut alt_pin_map = std::collections::BTreeMap::<&str, &str>::new();
    for instance_pin in &symbol.pins {
        if let Some(alternate) = instance_pin.alternate.as_deref() {
            if !alternate.is_empty() {
                alt_pin_map.insert(instance_pin.number.as_str(), alternate);
            }
        }
    }

    placed_library_pin_indexes
        .drain(..)
        .enumerate()
        .filter_map(|(pin_index, library_pin_index)| {
            let pin = library_pins[library_pin_index];
            if selected_unit
                .is_some_and(|unit_number| pin.unit_number != 0 && pin.unit_number != unit_number)
            {
                return None;
            }

            // upstream: SCH_SYMBOL::UpdatePins() altPinMap keeps the last
            //   placed pin (in m_pins order) carrying a non-empty alternate
            //   for each number; an empty alternate on a later duplicate does
            //   not clear it. The altPinDefs shape/type fallback (alternate
            //   missing from the library pin's map -> first alternate with
            //   matching shape+type) is unreachable on a fresh CLI load:
            //   upstream's placed-pin parser accepts only "alternate
            //   <name>"/uuid tokens, so placed pins carry no alternate
            //   definitions and altPinDefs is empty by construction; the
            //   fallback only fires on in-session rebinding after a lib
            //   change (GUI), which this loader never performs.
            // upstream: when the parser bound this record live, its
            //   effective alternate was selected at link time; appended
            //   library pins (no record) and fallback symbols resolve
            //   through alt_pin_map here
            let effective_alternate: Option<(String, String)> =
                match live_record_by_lib.get(library_pin_index).copied().flatten() {
                    Some(record_index) => {
                        symbol.pins[record_index].effective_alternate.clone()
                    }
                    None => alt_pin_map
                        .get(pin.number.as_deref().unwrap_or_default())
                        .and_then(|alternate| pin.alternates.get(*alternate))
                        .map(|alternate| {
                            (
                                alternate.name.clone(),
                                alternate.electrical_type.clone(),
                            )
                        }),
                };

            Some(ProjectedSymbolPin {
                pin_index,
                at: project_symbol_pin_at(symbol, pin.at.unwrap_or([0.0, 0.0])),
                base_name: pin.name.clone(),
                name: effective_alternate
                    .as_ref()
                    .map(|(name, _)| name.clone())
                    .or_else(|| pin.name.clone()),
                number: pin.number.clone(),
                electrical_type: effective_alternate
                    .map(|(_, kind)| kind)
                    .or_else(|| pin.electrical_type.clone()),
                visible: pin.visible,
            })
        })
        .collect()
}

// upstream: SCH_SYMBOL::GetPins( &sheet ) pin projection
// parity_status: partial
// local_kind: local-only-transitional
// divergence: emits screen-scoped projected child slots instead of live SCH_PIN objects; the
// enclosing cache adds occurrence scope, but no pointer-order equivalence is claimed
// local_only_reason: adapts library pin records to the current connection-point/cache carrier
// replaced_by: live SCH_PIN children in the occurrence-owned graph
// remove_when: graph item identity no longer depends on parsed-library projections
pub(super) fn projected_symbol_pins(
    symbol: &Symbol,
    screen_item_index: usize,
    sheet_path: Option<&LoadedSheetPath>,
) -> Vec<ConnectionMember> {
    let projected_pins = sheet_path
        .map(|sheet_path| projected_symbol_pin_info_for_sheet(symbol, sheet_path))
        .unwrap_or_else(|| projected_symbol_pin_info(symbol));
    projected_pins
        .into_iter()
        .map(|pin| ConnectionMember {
            kind: ConnectionMemberKind::SymbolPin,
            source_item: ConnectionItemIdentity::SymbolPin {
                screen_item_index,
                pin_index: pin.pin_index,
            },
            at: pin.at,
            symbol_uuid: symbol.uuid.clone(),
            pin_number: pin.number,
            electrical_type: pin.electrical_type,
            is_bus_label: false,
            visible: pin.visible,
        })
        .collect()
}

// upstream: generic SCH_ITEM insertion into CONNECTION_GRAPH's connection map
// parity_status: partial
// local_kind: local-only-transitional
// divergence: packages an item index and reduced kind instead of retaining the concrete SCH_ITEM
// local_only_reason: adapts current model items to the connection-point snapshot carrier
// replaced_by: concrete screen item handles in the graph connection map
// remove_when: cache construction consumes native modeled item identities
pub(super) fn screen_item_connection_member(
    kind: ConnectionMemberKind,
    at: [f64; 2],
    screen_item_index: usize,
    symbol_uuid: Option<String>,
    visible: bool,
    is_bus_label: bool,
) -> ConnectionMember {
    ConnectionMember {
        kind,
        source_item: ConnectionItemIdentity::ScreenItem { screen_item_index },
        at,
        symbol_uuid,
        pin_number: None,
        electrical_type: None,
        is_bus_label,
        visible,
    }
}

// Upstream parity: reduced local connection-point owner used before subgraph grouping. This still
// stores reduced members instead of live `SCH_ITEM*`, but symbol-pin dedup now keys by both symbol
// UUID and pin number so stacked pins stay distinct the way separate `SCH_PIN` items do upstream.
// It also now merges near-equal projected/item points onto one connection-point owner instead of
// splitting them by raw float bits, matching the exercised KiCad geometry behavior more closely on
// the shared graph path.
pub(super) fn push_connection_member(
    snapshot: &mut BTreeMap<PointKey, ConnectionPointSnapshot>,
    member: ConnectionMember,
) {
    let source_item_index = member.source_item.screen_item_index();
    let key = snapshot
        .keys()
        .copied()
        .find(|key| points_equal(member.at, [f64::from_bits(key.0), f64::from_bits(key.1)]))
        .unwrap_or_else(|| point_key(member.at));
    let entry = snapshot
        .entry(key)
        .or_insert_with(|| ConnectionPointSnapshot {
            at: member.at,
            members: Vec::new(),
            source_items: BTreeMap::new(),
        });
    entry
        .source_items
        .entry(source_item_index)
        .or_default()
        .insert(member.kind);

    if member.kind == ConnectionMemberKind::SymbolPin {
        if let Some(existing) = entry
            .members
            .iter_mut()
            .find(|existing| existing.source_item == member.source_item)
        {
            if member.visible && !existing.visible {
                *existing = member;
            }

            return;
        }
    }

    entry.members.push(member);
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity source-item connection map
// parity_status: partial
// local_kind: upstream-native
// divergence: point member ownership is tracked, while segment-interior item links remain absent
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[cfg(test)]
pub(super) fn move_source_item_kind(
    source: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    destination: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    kind: ConnectionMemberKind,
) {
    let indexes = source
        .iter_mut()
        .filter_map(|(index, kinds)| kinds.remove(&kind).then_some(*index))
        .collect::<Vec<_>>();
    source.retain(|_, kinds| !kinds.is_empty());
    for index in indexes {
        destination.entry(index).or_default().insert(kind);
    }
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity junction-on-bus connection branch
// parity_status: partial
// local_kind: upstream-native
// divergence: copies point ownership for layered junctions without the upstream item connection cache
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[cfg(test)]
pub(super) fn copy_source_item_kind(
    source: &BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    destination: &mut BTreeMap<usize, BTreeSet<ConnectionMemberKind>>,
    kind: ConnectionMemberKind,
) {
    for index in source
        .iter()
        .filter_map(|(index, kinds)| kinds.contains(&kind).then_some(index))
    {
        destination.entry(*index).or_default().insert(kind);
    }
}

pub(super) fn connection_member_matches_projected_symbol_pin(
    member: &ConnectionMember,
    symbol: &Symbol,
    pin: &ProjectedSymbolPin,
) -> bool {
    member.kind == ConnectionMemberKind::SymbolPin
        && member.symbol_uuid == symbol.uuid
        && member.pin_number == pin.number
        && points_equal(member.at, pin.at)
}


pub(super) fn is_auto_generated_net_name(net_name: &str) -> bool {
    net_name.starts_with("unconnected-(") || net_name.starts_with("Net-(")
}

pub(super) fn reduced_short_net_name(net_name: &str) -> String {
    net_name
        .rsplit(['.', '/'])
        .next()
        .unwrap_or(net_name)
        .to_string()
}

// Upstream parity: reduced local analogue for `SCH_PIN::GetEffectivePadNumber()`. This still
// uses reduced stacked-pin text instead of live `SCH_PIN` state, but it now applies the same
// exercised "smallest logical number" branch to default-net naming instead of always using the
// raw shown pin number. Remaining divergence is fuller stacked-pin parsing beyond the reduced
// bracketed notation helper.
pub(super) fn reduced_effective_pad_number(pin_number: &str) -> String {
    crate::string_utils::stacked_pin_notation_first(pin_number).into_owned()
}

// upstream: SCH_CONNECTION::IsBusLabel after UnescapeString
// parity_status: same
// local_kind: upstream-native
// divergence: none for vector/group recognition
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(super) fn reduced_text_has_bus_syntax(text: &str) -> bool {
    let unescaped = crate::string_utils::unescape_string_netname(text);
    crate::net_settings::NetSettings::parse_bus_vector(&unescaped).is_some()
        || crate::net_settings::NetSettings::parse_bus_group(&unescaped).is_some()
}

// upstream: SCHEMATIC_SETTINGS::SubReference()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads the typed project settings slice rather than the live SCHEMATIC_SETTINGS
// local_only_reason: supplies the configured per-unit token while the loader remains a parsed tree
// replaced_by: live schematic settings owner when pin connections become native objects
// remove_when: graph pin naming reads GetRef(aPath, true) from the occurrence-owned symbol
pub(crate) fn schematic_subreference(
    project: Option<&crate::loader::LoadedProjectSettings>,
    unit_number: i32,
) -> String {
    schematic_subreference_with_separator(project, unit_number, true)
}

// upstream: SCHEMATIC_SETTINGS::SubReference( aUnit, aAddSeparator )
// parity_status: partial
// local_kind: local-only-transitional
// divergence: reads the typed project settings slice rather than the live SCHEMATIC_SETTINGS
// local_only_reason: supplies the configured per-unit token while the loader remains a parsed tree
// replaced_by: live schematic settings owner when pin connections become native objects
// remove_when: graph pin naming reads GetRef(aPath, true) from the occurrence-owned symbol
pub(crate) fn schematic_subreference_with_separator(
    project: Option<&crate::loader::LoadedProjectSettings>,
    unit_number: i32,
    add_separator: bool,
) -> String {
    if unit_number < 1 {
        return String::new();
    }

    let settings = project.map(|project| &project.schematic);
    let separator = settings.map_or(0, |settings| settings.subpart_id_separator);
    let first_id = settings.map_or(i32::from(b'A'), |settings| settings.subpart_first_id);
    let mut suffix = String::new();
    if add_separator && separator != 0 {
        if let Some(separator) = char::from_u32(separator as u32) {
            suffix.push(separator);
        }
    }

    if (i32::from(b'0')..=i32::from(b'9')).contains(&first_id) {
        suffix.push_str(&unit_number.to_string());
    } else if let Some(first_id) = char::from_u32(first_id as u32) {
        suffix.push_str(&crate::model::letter_sub_reference(unit_number, first_id));
    }
    suffix
}

pub(super) fn reduced_force_no_connect_net_name(
    name: &str,
    pin: Option<&LiveReducedBasePinPayload>,
) -> String {
    let mut name = name.replacen("Net-(", "unconnected-(", 1);
    if let Some(pin_number) = pin.and_then(|pin| pin.number.as_deref()) {
        // GetDefaultNetName(forceNoConnect=true): the named-pin branch
        //   (lib base name != number) always carries the pad suffix when
        //   unconnected; generated names from that branch are exactly
        //   the ones not already ending in "-Pad{effective}" (the pad
        //   and duplicate branches already carry the suffix). The
        //   emitted token is the lib base name, while key.name holds
        //   the shown (alternate-aware) name, so match on the suffix.
        let pad_suffix = format!("-Pad{})", reduced_effective_pad_number(pin_number));
        if name.contains("unconnected-(") && !name.contains(&pad_suffix) {
            if let Some(end) = name.rfind(')') {
                name.insert_str(end, &pad_suffix[..pad_suffix.len() - 1]);
            }
        }
    }
    name
}
