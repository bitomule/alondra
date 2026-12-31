// implements: spec-help
//! The spec help behind C functions, for Swift: `include/spec_help.h` says what each one takes and
//! gives. Questions and answers are JSON. A failure inside Probata is answered, never let through.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

use alondra_language::Lang;
use alondra_spec_help::{Checked, PROBATA_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::json;

static OPEN_PROJECTS: AtomicUsize = AtomicUsize::new(0);

pub struct Project {
    checked: Checked,
    lang: Lang,
}

#[repr(C)]
pub struct Answer {
    bytes: *mut u8,
    length: usize,
}

#[derive(Deserialize)]
struct CheckRequest {
    language: Lang,
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    path: String,
    text: String,
}

#[derive(Deserialize)]
struct Cursor {
    path: String,
    text: String,
    line: u32,
    column: u32,
}

fn guarded<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok().flatten()
}

fn answered<T: Serialize>(work: impl FnOnce() -> Option<T>) -> Answer {
    match guarded(|| serde_json::to_vec(&work()?).ok()) {
        Some(json) => {
            let bytes = Box::into_raw(json.into_boxed_slice());
            Answer { bytes: bytes.cast(), length: bytes.len() }
        }
        None => Answer { bytes: std::ptr::null_mut(), length: 0 },
    }
}

/// # Safety
/// `request` points to `length` bytes that stay as they are during the call.
unsafe fn read<T: for<'a> Deserialize<'a>>(request: *const u8, length: usize) -> Option<T> {
    serde_json::from_slice(unsafe { std::slice::from_raw_parts(request, length) }).ok()
}

/// # Safety
/// `request` points to `length` bytes that stay as they are during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_check(request: *const u8, length: usize) -> *mut Project {
    let project = guarded(|| {
        let CheckRequest { language, files } = unsafe { read(request, length) }?;
        let sources: Vec<(String, String)> = files.into_iter().map(|file| (file.path, file.text)).collect();
        Some(Project { checked: Checked::of(&sources), lang: language })
    });
    project.map_or(std::ptr::null_mut(), |project| {
        OPEN_PROJECTS.fetch_add(1, Ordering::Relaxed);
        Box::into_raw(Box::new(project))
    })
}

/// A check that ends in a failure of its own, for the tests: an app that never asks for it does not
/// carry it.
#[unsafe(no_mangle)]
pub extern "C" fn alondra_spec_help_failing_check() -> *mut Project {
    guarded(|| -> Option<*mut Project> { panic!("a failure asked for by a test") }).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `project` came from `alondra_spec_help_check` and is still open, and `path` points to `length`
/// bytes that stay as they are during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_knows(project: *const Project, path: *const u8, length: usize) -> bool {
    let project = unsafe { &*project };
    guarded(|| Some(project.checked.knows(&unsafe { read::<String>(path, length) }?))).unwrap_or(false)
}

/// # Safety
/// `project` came from `alondra_spec_help_check` and is still open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_problems(project: *const Project) -> Answer {
    let project = unsafe { &*project };
    answered(|| {
        Some(project.checked.problems().iter().map(|problem| json!({
            "path": problem.path,
            "line": problem.line,
            "code": problem.code,
            "message": problem.said(project.lang),
            "element": problem.element,
        })).collect::<Vec<_>>())
    })
}

/// # Safety
/// `project` came from `alondra_spec_help_check` and is still open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_elements(project: *const Project) -> Answer {
    let project = unsafe { &*project };
    answered(|| project.checked.elements().ok())
}

/// # Safety
/// `project` came from `alondra_spec_help_check` and is still open, and `request` points to `length`
/// bytes that stay as they are during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_offers(project: *const Project, request: *const u8, length: usize) -> Answer {
    let project = unsafe { &*project };
    answered(|| {
        let at: Cursor = unsafe { read(request, length) }?;
        Some(project.checked.offers(&at.path, &at.text, at.line, at.column, project.lang))
    })
}

/// # Safety
/// As `alondra_spec_help_offers`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_name(project: *const Project, request: *const u8, length: usize) -> Answer {
    let project = unsafe { &*project };
    answered(|| {
        let at: Cursor = unsafe { read(request, length) }?;
        Some(json!({ "name": project.checked.name(&at.path, &at.text, at.line, at.column, project.lang) }))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn alondra_spec_help_version() -> Answer {
    answered(|| Some(PROBATA_VERSION))
}

/// # Safety
/// `answer` came from one of these functions and was not given back before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_free(answer: Answer) {
    if !answer.bytes.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(answer.bytes, answer.length)) });
    }
}

/// # Safety
/// `project` came from `alondra_spec_help_check` and was not closed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alondra_spec_help_close(project: *mut Project) {
    drop(unsafe { Box::from_raw(project) });
    OPEN_PROJECTS.fetch_sub(1, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn alondra_spec_help_open_projects() -> usize {
    OPEN_PROJECTS.load(Ordering::Relaxed)
}
