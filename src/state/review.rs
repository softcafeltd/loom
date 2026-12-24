use std::collections::BTreeMap;

use loom_core::review::Review;

use crate::message::Message;

/// What came from outside and was not looked at yet, and the send that
/// waits until it is.
#[derive(Debug, Default)]
pub(crate) struct Reviews {
    pub waiting: BTreeMap<String, Review>,
    pub held: Option<HeldSend>,
}

#[derive(Debug)]
pub(crate) struct HeldSend {
    pub owners: Vec<String>,
    pub message: Box<Message>,
}

impl Reviews {
    pub(crate) fn from_saved(reviews: Vec<Review>) -> Self {
        Self {
            waiting: reviews
                .into_iter()
                .map(|review| (review.owner_id.clone(), review))
                .collect(),
            held: None,
        }
    }

    pub(crate) fn held_reviews(&self) -> impl Iterator<Item = &Review> {
        self.held
            .iter()
            .flat_map(|held| &held.owners)
            .filter_map(|owner| self.waiting.get(owner))
    }
}
