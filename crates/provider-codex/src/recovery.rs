//! What proves that a new Codex process can resume a thread a host that ended left: the account
//! it ran on was one Codex manages, the private mapping from Alondra's session to Codex's thread,
//! and, when asked, that Codex still keeps that thread. The thread is gone when its mapping is not
//! there or Codex answers that it keeps no rollout of it; a Codex that does not start or answer
//! leaves it unproven.
use alondra_engine_ports::agent_workers::{RecoveryRequest, Unrecoverable};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn recovery_evidence(request: &RecoveryRequest<'_>) -> Result<(), Unrecoverable> {
    if !request.managed_identity {
        return Err(Unrecoverable::Unproven("This Codex session has no retained managed-account proof. A fresh native process cannot resume an unverified or API-key identity".into()));
    }
    let thread = thread_mapping(request.state_root, request.native_environment, request.session.native(), request.account)?;
    if request.require_history {
        let executable = (request.native_executable)().map_err(|error| Unrecoverable::Unproven(format!("Locating the original Codex executable: {error}")))?;
        match request.accounts.retained_codex_thread(&executable, request.native_environment, &thread, request.directory) {
            Ok(true) => {}
            Ok(false) => return Err(Unrecoverable::Gone("Codex keeps no saved rollout of the session's thread".into())),
            Err(error) => return Err(Unrecoverable::Unproven(format!("Codex could not be asked about the session's thread: {error}"))),
        }
    }
    Ok(())
}

fn thread_mapping(state_root:&Path,native_environment:&BTreeMap<String,String>,session:&str,account:&str)->Result<String,Unrecoverable>{
    use std::os::unix::fs::{MetadataExt,OpenOptionsExt};use std::io::Read;use sha2::Digest;
    let directory=state_root.join("native-threads");let path=directory.join(session);
    let fail=||Unrecoverable::Unproven("The original private Codex thread mapping is unavailable. Restore the retained session instead of starting another thread".to_owned());
    let parent=std::fs::symlink_metadata(&directory).map_err(|_|fail())?;
    let before=std::fs::symlink_metadata(&path).map_err(|error|if error.kind()==std::io::ErrorKind::NotFound && parent.is_dir() && !parent.file_type().is_symlink(){Unrecoverable::Gone("Alondra keeps no mapping of the session to a Codex thread".into())}else{fail()})?;
    if !parent.is_dir() || parent.file_type().is_symlink() || parent.mode()&0o777!=0o700 || !before.is_file() || before.file_type().is_symlink() || before.mode()&0o777!=0o600 || before.uid()!=parent.uid() || before.nlink()!=1 || before.len()>1024{return Err(fail())}
    let mut file=std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC).open(path).map_err(|_|fail())?;
    let actual=file.metadata().map_err(|_|fail())?;if before.dev()!=actual.dev() || before.ino()!=actual.ino(){return Err(fail())}
    let mut bytes=Vec::new();file.by_ref().take(1025).read_to_end(&mut bytes).map_err(|_|fail())?;if bytes.len()>1024{return Err(fail())}
    let value:serde_json::Value=serde_json::from_slice(&bytes).map_err(|_|fail())?;
    let home=sha2::Sha256::digest(native_environment.get("CODEX_HOME").map(String::as_str).unwrap_or("native_default").as_bytes()).iter().map(|byte|format!("{byte:02x}")).collect::<String>();
    if value["accountId"].as_str()!=Some(account) || value["homeDigest"].as_str()!=Some(home.as_str()) || !value["threadId"].as_str().is_some_and(|id|!id.is_empty() && id.len()<=256){return Err(fail())}Ok(value["threadId"].as_str().expect("validated above").to_owned())
}

