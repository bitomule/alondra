//! The Agents screen: each Claude Code instance, whether it is connected, the tasks assigned to
//! it and, when alondrad reports its runtime, what the session is doing. Finishing one task
//! never finishes the agent or its other tasks.


use super::App;

impl App {
    /// The selected node's Views document carries its activity and runtime context.
    pub(super) fn load_threads(&mut self) {
        self.load_selected_view();
    }
}
