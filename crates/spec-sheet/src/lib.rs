// implements: task-specs-screen
//! The sheet of a spec: an element of the specs read from the text of its file, changed field by
//! field and written back with only the lines of what changed; and the commands that add, rename,
//! take out and replace. Pure text, without screen, disk or network, shared by the daemon and the
//! clients.

pub mod commands;
pub mod decision;
pub mod feature;
pub mod machine;
#[cfg(test)]
mod reading_tests;
