use super::*;
use alondra_domain_model::{AttachmentRef, Author, CardKind, CardSpec, Interaction, InteractionPayload, Recipient, Scope};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nbody";

fn state_with(home: &Path, files: &[(&str, &str, &[u8])]) -> DomainState {
    let mut state = DomainState::new("epoch");
    let attachments = files.iter().map(|(digest, name, bytes)| {
        let reference = format!("files/domain-v2/{digest}");
        if !bytes.is_empty() {
            std::fs::create_dir_all(home.join("files/domain-v2")).unwrap();
            std::fs::write(home.join(&reference), bytes).unwrap();
        }
        AttachmentRef { id: (*name).into(), name: (*name).into(), content_digest: (*digest).into(), content_reference: reference, bytes: bytes.len() as u64 }
    }).collect();
    let id = alondra_domain_model::InteractionId::from("card-1");
    state.interactions.insert(id.clone(), Interaction { shortened: false,
        attachments, id, scope: Scope::Task { task_id: "task".into() }, author: Author::System, recipient: Recipient::User,
        body: "Done".into(), blocking: false, subject: None, payload: InteractionPayload::Question { options: vec![], answer: None },
        revision: 1, order: 1, withdrawn: false, card: CardSpec::new(CardKind::Review, "Done"), clarification: None, snoozed_until: None,
        resurfaced_at_revision: None, system_card: None,
    });
    state
}

// An image is told by how its stored copy starts: its name carries no extension.
#[test]
fn a_stored_image_is_listed_by_its_content_and_not_by_its_name() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let (image, text, missing) = ("1".repeat(64), "2".repeat(64), "3".repeat(64));
    let state = state_with(&home, &[(&image, "iPhone Air, oscuro (35 %)", PNG), (&text, "notes", b"plain words"), (&missing, "gone", b"")]);
    assert_eq!(image_digests(&home, &state), [image]);
}
