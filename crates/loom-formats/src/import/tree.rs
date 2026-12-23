use loom_core::domain::{
    collection::{Collection, SavedRequest},
    group::{ImportedCollection, ImportedGroup},
    model::AuthSettings,
    request::KeyValue,
};

pub(super) const MAX_DEPTH: usize = 50;

pub(super) enum Node {
    Folder(Box<Folder>),
    Request(Box<SavedRequest>),
}

pub(super) struct Folder {
    pub name: String,
    pub auth: AuthSettings,
    pub headers: Vec<KeyValue>,
    pub nodes: Vec<Node>,
}

/// The collection its nodes make up. Loom keeps headers on requests only, so
/// `headers` and those of each folder are written into the requests inside.
pub(super) fn assemble(
    collection: Collection,
    headers: &[KeyValue],
    nodes: Vec<Node>,
) -> ImportedCollection {
    let (requests, groups) = place(nodes, headers, &collection.id, None);
    ImportedCollection {
        collection,
        requests,
        groups,
        flows: Vec::new(),
    }
}

fn place(
    nodes: Vec<Node>,
    headers: &[KeyValue],
    collection_id: &str,
    group_id: Option<&str>,
) -> (Vec<SavedRequest>, Vec<ImportedGroup>) {
    let mut requests = Vec::new();
    let mut groups = Vec::new();
    for (sort_order, node) in (0_i64..).zip(nodes) {
        match node {
            Node::Request(mut request) => {
                collection_id.clone_into(&mut request.collection_id);
                request.group_id = group_id.map(str::to_owned);
                request.sort_order = sort_order;
                inherit(&mut request.headers, headers);
                requests.push(*request);
            }
            Node::Folder(folder) => {
                let id = uuid::Uuid::new_v4().to_string();
                let mut passed_on = folder.headers;
                inherit(&mut passed_on, headers);
                let (requests, inner) = place(folder.nodes, &passed_on, collection_id, Some(&id));
                groups.push(ImportedGroup {
                    id,
                    parent_id: group_id.unwrap_or(collection_id).to_owned(),
                    parent_is_collection: group_id.is_none(),
                    name: folder.name,
                    sort_order,
                    auth: folder.auth,
                    requests,
                    groups: inner,
                });
            }
        }
    }
    (requests, groups)
}

fn inherit(own: &mut Vec<KeyValue>, outer: &[KeyValue]) {
    let missing: Vec<KeyValue> = outer
        .iter()
        .filter(|header| header.enabled && !header.key.is_empty())
        .filter(|header| {
            !own.iter()
                .any(|row| row.enabled && row.key.eq_ignore_ascii_case(&header.key))
        })
        .map(|header| KeyValue {
            id: uuid::Uuid::new_v4().to_string(),
            ..header.clone()
        })
        .collect();
    own.extend(missing);
}
