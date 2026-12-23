// implements: tui-task-lists
//! The views the daemon refused: none is asked again on its own, only when the user asks for it.

use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct FailedViews(BTreeSet<String>);

impl FailedViews {
    pub fn refused(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    pub fn remember(&mut self, key: &str) {
        self.0.insert(key.to_owned());
    }

    pub fn ask_again(&mut self, key: &str) {
        self.0.remove(key);
    }

    pub fn ask_again_under(&mut self, prefix: &str) {
        self.0.retain(|key| !key.starts_with(prefix));
    }

    pub fn ask_all_again(&mut self) {
        self.0.clear();
    }
}
