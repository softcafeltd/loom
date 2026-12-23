/// The schema of a GraphQL endpoint, kept as the introspection JSON or SDL it
/// was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphqlSchema {
    pub id: String,
    /// `None` for a request that is in no collection.
    pub collection_id: Option<String>,
    pub endpoint: String,
    pub source: String,
    pub fetched_at: i64,
}

impl GraphqlSchema {
    pub fn new(
        collection_id: Option<String>,
        endpoint: impl Into<String>,
        source: impl Into<String>,
        fetched_at: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id,
            endpoint: endpoint.into(),
            source: source.into(),
            fetched_at,
        }
    }
}
