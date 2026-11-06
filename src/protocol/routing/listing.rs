//! The list a client reads: one entry for each served id, one for each role name, and the row
//! that stands for a served id several rows share.
//!
//! The routing view has one row per catalog entry, and entries may report under the same served
//! id (a **family**, R-M3-59: one model in several contexts or builds behind one name). The port
//! routes such an id to one member — the one that runs, else the family's preferred member, else
//! the catalog's default if it is a member — and its list names the id once, with **that**
//! member's facts: its `context_length`, its `loaded` and its `engine`. [`RoutingView::listed`] is
//! the list, [`RoutingView::entry_named`] the document of one name, and [`RoutingView::family_answer`]
//! the one rule both and the routing table (`inference_gateway::routing::decide`) choose a member
//! with, so the list never advertises one row for an id and routes the id to another.
//!
//! A row of a family stays reachable under its own key, as before: the list shows the entry of the
//! id, not every row. **A role is a name a client sends, so it is an entry of its own**, listed
//! after the served ids in the catalog's order: the role's name as the `id`, and the facts of the
//! row the role routes to, which is the row that carries it whether or not that row stands for its
//! served id. An id is never listed twice. **The model the port answers for — the one that runs,
//! or the sleeping one the launch gate would wake — is the first entry**, so that a client that
//! names the first model of the list names the one that serves; every other entry keeps the
//! catalog's order. Start at [`RoutingView::listed`].

use super::{RoutingModel, RoutingView};
use std::collections::{HashMap, HashSet};

/// One entry of the list: the id a client sends and the row whose facts the entry states. A served
/// id is its row's own `served_model_id`; a role name is the name of a role the row carries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Listed<'a> {
    /// The id of the entry.
    pub(crate) id: &'a str,
    /// The row the id routes to.
    pub(crate) model: &'a RoutingModel,
}

impl RoutingView {
    /// The model this port answers for: the one that is loaded, and while none is, the one the
    /// launch gate would wake (`wake`, its catalog key). `None` when the daemon runs nothing and
    /// would wake nothing. A request that names no model means this one.
    pub(crate) fn answering(&self, wake: Option<&str>) -> Option<&RoutingModel> {
        self.loaded().or_else(|| wake.and_then(|key| self.row(key)))
    }

    /// The member of `family` — the rows that report under one served id, more than one of them —
    /// that answers the shared id, `target` being the model the port answers for
    /// ([`Self::answering`]): the model that runs when it is a member (R-M3-59), else the member
    /// that aliases the id, the family's preferred member (R-M3-59b), else the catalog's default
    /// when it is a member. `None` when none of the three is: the family names no request the port
    /// can take, and a request for it is the 404.
    pub(crate) fn family_answer<'a>(
        &'a self,
        family: &[&'a RoutingModel],
        target: Option<&'a RoutingModel>,
    ) -> Option<&'a RoutingModel> {
        let id = family.first()?.served_model_id.as_str();
        let shares = |model: &&RoutingModel| family.iter().any(|member| member.key == model.key);
        target
            .filter(shares)
            .or_else(|| self.preferred_member(id))
            .or_else(|| {
                self.default
                    .as_deref()
                    .and_then(|key| self.row(key))
                    .filter(shares)
            })
    }

    /// The row that stands for the family `family` in a list: the member the port answers the id
    /// with ([`Self::family_answer`]), else the family's first row in the catalog's order, which is
    /// also what a document of the id has always been when nothing answers it.
    fn family_entry<'a>(
        &'a self,
        family: &[&'a RoutingModel],
        target: Option<&'a RoutingModel>,
    ) -> Option<&'a RoutingModel> {
        self.family_answer(family, target)
            .or_else(|| family.first().copied())
    }

    /// The entries a client is shown: the served ids ([`Self::served_entries`]) and then the role
    /// names ([`Self::role_entries`]). Every id is listed once, and every entry is the row the
    /// routing table sends the id to. `wake` is the key of the model the launch gate would wake
    /// ([`Self::answering`]). **The model this port answers for comes first**, under its served
    /// id, whatever the routing word of the port: a client that takes the first name of the list
    /// names the model that runs. The other entries keep the catalog's order.
    pub(crate) fn listed(&self, wake: Option<&str>) -> Vec<Listed<'_>> {
        let mut entries: Vec<Listed<'_>> = self
            .served_entries(wake)
            .into_iter()
            .map(|model| Listed {
                id: model.served_model_id.as_str(),
                model,
            })
            .collect();
        let answering = self.answering(wake).and_then(|answering| {
            entries
                .iter()
                .position(|entry| entry.model.key == answering.key)
        });
        if let Some(head) = answering.and_then(|at| entries.get_mut(..=at)) {
            head.rotate_right(1);
        }
        let roles = self.role_entries(&entries);
        entries.extend(roles);
        entries
    }

    /// The rows that stand for a served id, **one for each served id**, in the catalog's order of
    /// the first row that reports the id. A served id only one row reports is that row. A shared id
    /// is the row that stands for its family ([`Self::family_entry`]): the model that runs, if it
    /// is a member, else the member the port would route the id to, else the family's first row.
    /// The other members are not listed under the id; each is still reachable under its own key,
    /// and under its role names ([`Self::role_entries`]).
    fn served_entries(&self, wake: Option<&str>) -> Vec<&RoutingModel> {
        let target = self.answering(wake);
        let mut order: Vec<&str> = Vec::new();
        let mut families: HashMap<&str, Vec<&RoutingModel>> = HashMap::new();
        for model in &self.models {
            let id = model.served_model_id.as_str();
            let family = families.entry(id).or_insert_with(|| {
                order.push(id);
                Vec::new()
            });
            family.push(model);
        }
        order
            .into_iter()
            .filter_map(|id| families.get(id))
            .filter_map(|family| match family.as_slice() {
                [only] => Some(*only),
                _ => self.family_entry(family, target),
            })
            .collect()
    }

    /// The row the document of `name` (`GET /v1/models/{name}`) is: the row a **key** names, else
    /// — for a served id several rows share — the entry the list shows for it, else the row
    /// [`Self::resolve`] finds. The document of an id is thereby the object the list carries for
    /// it, and the document of a key is that row whether or not the list shows it.
    pub(crate) fn entry_named(&self, name: &str, wake: Option<&str>) -> Option<&RoutingModel> {
        if let Some(row) = self.row(name) {
            return Some(row);
        }
        let family = self.served_family(name);
        if family.len() > 1 {
            return self.family_entry(&family, self.answering(wake));
        }
        self.resolve(name).map(|resolved| resolved.model)
    }

    /// The entries of the role names, in the catalog's order of the rows and the roles' name order
    /// within a row: the name of a role as the `id`, and the row that carries the role, because
    /// that is the row a request for the name is routed to ([`Self::resolve`]) — the member of a
    /// family that carries it, not the member that stands for the family's id. `served` is what is
    /// listed already. A name that is an id of that list, or that another name of the view
    /// resolves first (a key, an alias), is not a role of its row for a client and is skipped, so
    /// no id is listed twice and no entry shows a row the id is not routed to.
    fn role_entries<'a>(&'a self, served: &[Listed<'a>]) -> Vec<Listed<'a>> {
        let mut seen: HashSet<&str> = served.iter().map(|entry| entry.id).collect();
        self.models
            .iter()
            .flat_map(|model| {
                model.roles.iter().map(move |role| Listed {
                    id: role.name.as_str(),
                    model,
                })
            })
            .filter(|entry| {
                self.resolve(entry.id)
                    .is_some_and(|resolved| resolved.model.key == entry.model.key)
            })
            .filter(|entry| seen.insert(entry.id))
            .collect()
    }
}
