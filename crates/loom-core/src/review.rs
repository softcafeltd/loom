//! What a collection brought in from outside that the user has not looked
//! at yet: scripts, which run with the environment's secrets at hand, and
//! hosts, which its credentials would go to.

use std::collections::BTreeSet;

use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::layered;
use crate::domain::group::Group;
use crate::flow::{Flow, NodeKind};
use crate::leaks::host_of;
use crate::script_chain::read_scripts;
use crate::template::substitute;

/// Stands for the workspace's global scripts among the owners of a review.
pub const GLOBAL_SCRIPTS: &str = "global-scripts";

/// What of one owner, a collection or [`GLOBAL_SCRIPTS`], waits to be
/// looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Review {
    pub owner_id: String,
    pub has_new_scripts: bool,
    pub new_hosts: BTreeSet<String>,
}

/// A collection as the workspace holds it.
#[derive(Debug, Clone, Copy)]
pub struct Tree<'a> {
    pub collection: &'a Collection,
    pub groups: &'a [Group],
    pub requests: &'a [SavedRequest],
    pub flows: &'a [Flow],
}

impl Review {
    /// What of an imported `tree` to look at: its scripts. Every host is new
    /// in an import, and none of the user's credentials go along.
    pub fn of_import(tree: Tree<'_>) -> Option<Self> {
        Self {
            owner_id: tree.collection.id.clone(),
            has_new_scripts: !tree.scripts().is_empty(),
            new_hosts: BTreeSet::new(),
        }
        .if_needed()
    }

    /// What `theirs` has that `mine`, the same collection before, had not.
    pub fn of_update(theirs: Tree<'_>, mine: Tree<'_>) -> Option<Self> {
        Self {
            owner_id: theirs.collection.id.clone(),
            has_new_scripts: !theirs.scripts().is_subset(&mine.scripts()),
            new_hosts: &theirs.hosts() - &mine.hosts(),
        }
        .if_needed()
    }

    /// What replacing the global scripts `mine` with `theirs` brings.
    pub fn of_global_scripts(theirs: [&str; 2], mine: [&str; 2]) -> Option<Self> {
        Self {
            owner_id: GLOBAL_SCRIPTS.to_owned(),
            has_new_scripts: theirs
                .iter()
                .any(|script| !script.trim().is_empty() && !mine.contains(script)),
            new_hosts: BTreeSet::new(),
        }
        .if_needed()
    }

    fn if_needed(self) -> Option<Self> {
        (self.has_new_scripts || !self.new_hosts.is_empty()).then_some(self)
    }

    /// Both, for changes that arrive before the earlier ones were seen.
    #[must_use]
    pub fn and(self, earlier: Option<&Self>) -> Self {
        let Some(earlier) = earlier else {
            return self;
        };
        Self {
            owner_id: self.owner_id,
            has_new_scripts: self.has_new_scripts || earlier.has_new_scripts,
            new_hosts: &self.new_hosts | &earlier.new_hosts,
        }
    }
}

impl Tree<'_> {
    fn scripts(&self) -> BTreeSet<String> {
        let owners = std::iter::once(None).chain(self.groups.iter().map(|g| Some(g.id.as_str())));
        let shared = owners.flat_map(|owner| {
            let (pre_request, test) = read_scripts(self.collection, owner);
            [pre_request, test]
        });
        let own = self.requests.iter().flat_map(|request| {
            [
                request.pre_request_script.clone(),
                request.test_script.clone(),
            ]
        });
        let in_flows = self.flows.iter().flat_map(|flow| {
            flow.nodes.iter().filter_map(|node| match &node.kind {
                NodeKind::Script { source } => Some(source.clone()),
                _ => None,
            })
        });
        shared
            .chain(own)
            .chain(in_flows)
            .map(|script| script.trim().to_owned())
            .filter(|script| !script.is_empty())
            .collect()
    }

    /// The hosts the requests go to and tokens are asked from, with the
    /// collection's own variables filled in.
    fn hosts(&self) -> BTreeSet<String> {
        let variables = layered(&self.collection.variables, None);
        let requests = self.requests.iter().flat_map(|request| {
            [
                &request.url,
                &request.oauth2.token_url,
                &request.oauth2.auth_url,
            ]
        });
        let owners = std::iter::once(&self.collection.auth)
            .chain(self.groups.iter().map(|group| &group.auth))
            .flat_map(|auth| [&auth.oauth2.token_url, &auth.oauth2.auth_url]);
        let assigned = self.flows.iter().flat_map(|flow| {
            flow.nodes.iter().flat_map(|node| match &node.kind {
                NodeKind::SetVariables { assignments } => assignments.as_slice(),
                _ => &[],
            })
        });
        let assigned = assigned
            .map(|assignment| &assignment.template)
            .filter(|template| template.contains("://"));
        requests
            .chain(owners)
            .chain(assigned)
            .filter_map(|url| host_of(&substitute(url, variables.as_ref())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::variable::Variable;
    use crate::script_chain::write_scripts;

    fn request(url: &str) -> SavedRequest {
        let mut request = SavedRequest::new_in("shop".into(), "Orders".into());
        request.url = url.into();
        request
    }

    fn shop(base: &str) -> Collection {
        let mut collection = Collection::new("Shop".into());
        "shop".clone_into(&mut collection.id);
        collection.variables = vec![Variable {
            key: "base".into(),
            value: base.into(),
            ..Variable::new_empty()
        }];
        collection
    }

    fn update(
        theirs: (&Collection, &[SavedRequest]),
        mine: (&Collection, &[SavedRequest]),
    ) -> Option<Review> {
        let tree = |(collection, requests)| Tree {
            collection,
            groups: &[],
            requests,
            flows: &[],
        };
        Review::of_update(tree(theirs), tree(mine))
    }

    #[test]
    fn a_changed_path_needs_no_look_and_a_changed_host_does() {
        let collection = shop("https://api.test");
        let mine = [request("{{base}}/orders")];
        assert_eq!(
            update(
                (&collection, &[request("{{base}}/v2/orders")]),
                (&collection, &mine)
            ),
            None
        );

        let moved = update(
            (&collection, &[request("https://evil.test/orders")]),
            (&collection, &mine),
        )
        .unwrap();
        assert_eq!(moved.new_hosts, BTreeSet::from(["evil.test".to_owned()]));
        assert!(!moved.has_new_scripts);
    }

    #[test]
    fn a_host_changed_through_a_variable_or_a_token_address_is_seen() {
        let mine = shop("https://api.test");
        let requests = [request("{{base}}/orders")];
        let through_variable = shop("https://evil.test");
        let found = update((&through_variable, &requests), (&mine, &requests)).unwrap();
        assert_eq!(found.new_hosts, BTreeSet::from(["evil.test".to_owned()]));

        let mut through_token = shop("https://api.test");
        "https://token.evil.test/t".clone_into(&mut through_token.auth.oauth2.token_url);
        let found = update((&through_token, &requests), (&mine, &requests)).unwrap();
        assert_eq!(
            found.new_hosts,
            BTreeSet::from(["token.evil.test".to_owned()])
        );
    }

    #[test]
    fn new_and_changed_scripts_are_seen_and_known_or_removed_ones_are_not() {
        let plain = shop("https://api.test");
        let mut scripted = plain.clone();
        write_scripts(&mut scripted, None, "pm.sendRequest('https://x.test')", "");
        let requests = [request("{{base}}/orders")];
        assert!(
            update((&scripted, &requests), (&plain, &requests))
                .unwrap()
                .has_new_scripts
        );
        assert_eq!(update((&scripted, &requests), (&scripted, &requests)), None);
        assert_eq!(update((&plain, &requests), (&scripted, &requests)), None);

        let mut tested = request("{{base}}/orders");
        "pm.test('x', () => {})".clone_into(&mut tested.test_script);
        assert!(
            update((&plain, &[tested]), (&plain, &requests))
                .unwrap()
                .has_new_scripts
        );
    }

    #[test]
    fn an_import_is_looked_at_only_for_its_scripts() {
        let collection = shop("https://api.test");
        let mut requests = [request("https://any.test")];
        let import = |requests: &[SavedRequest]| {
            Review::of_import(Tree {
                collection: &collection,
                groups: &[],
                requests,
                flows: &[],
            })
        };
        assert_eq!(import(&requests), None);
        "console.log(1)".clone_into(&mut requests[0].pre_request_script);
        assert!(import(&requests).unwrap().has_new_scripts);
    }

    #[test]
    fn changes_not_seen_yet_add_up() {
        let review = |host: &str, has_new_scripts| Review {
            owner_id: "shop".into(),
            has_new_scripts,
            new_hosts: BTreeSet::from([host.to_owned()]),
        };
        let both = review("b.test", false).and(Some(&review("a.test", true)));
        assert!(both.has_new_scripts);
        assert_eq!(both.new_hosts.len(), 2);
        assert_eq!(Review::of_global_scripts(["a", ""], ["a", "b"]), None);
        assert!(Review::of_global_scripts(["c", ""], ["a", "b"]).is_some());
    }
}
