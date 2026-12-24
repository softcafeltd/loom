use std::fmt;
use std::sync::Arc;

use loom_store::vault::{KeyStore, VaultStatus, Zeroizing};

#[derive(Clone)]
pub(crate) struct RecoveryText(pub Arc<Zeroizing<String>>);

impl fmt::Debug for RecoveryText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryText(..)")
    }
}

pub(crate) struct VaultPanel {
    pub keys: Arc<dyn KeyStore>,
    pub status: Option<VaultStatus>,
    pub warning: Option<String>,
    pub require: bool,
    /// Encryption was required at the start and there is no key, so nothing is saved.
    pub holds_back: bool,
    pub recovery_shown: Option<RecoveryText>,
    pub import_text: Zeroizing<String>,
    pub importing: bool,
    pub outcome: Option<Result<String, String>>,
}

impl VaultPanel {
    pub(crate) fn new(keys: Arc<dyn KeyStore>, status: Option<VaultStatus>, require: bool) -> Self {
        let holds_back = require && matches!(status, Some(VaultStatus::Plaintext { .. }));
        let warning = match &status {
            _ if holds_back => None,
            Some(status @ (VaultStatus::Plaintext { .. } | VaultStatus::Locked(_))) => {
                Some(status.to_string())
            }
            _ => None,
        };
        Self {
            keys,
            status,
            warning,
            require,
            holds_back,
            recovery_shown: None,
            import_text: Zeroizing::new(String::new()),
            importing: false,
            outcome: None,
        }
    }
}
