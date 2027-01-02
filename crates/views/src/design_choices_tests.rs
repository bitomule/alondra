// implements: design-choices/a-question-with-several-designs-reads-well-in-every-app
//! The question with three designs of an invented screen the captures of the three apps show:
//! `tools/card_gallery.py --gallery design-choices` joins them.
use super::*;
use alondra_domain_model::{AttachmentRef, CardContent, CardKind, CardSpec, ContentKind, QuestionOption};
use alondra_view_model::AttachmentKind;
use serde_json::{Value, json};

const DESIGNS: [(&str, &str, u64); 3] = [
    ("Lista.png", "f5c743ce0301bdf47bfb4743e4b497af6e76c86e5fb70d7415dc9eab9d2b4a22", 32013),
    ("Tarjetas.png", "4d673374fca7ad3d01a43dc374c8d4b08976bb9787e81c6f9145fb0ff21b354b", 24096),
    ("Calendario.png", "5ff22988af6abd66bac2d236d83a7e2b59593977a1f4530b21ef6a4cc56172d8", 26548),
];

const CONTENT: &str = "Los tres enseñan los mismos alimentos; cambia lo primero que se ve.\n\n\
    Recomiendo **Calendario**: la gente abre la despensa para decidir qué cocinar hoy.";

fn option(id: &str, label: &str, description: &str) -> QuestionOption {
    serde_json::from_value(json!({ "id": id, "label": label, "description": description })).unwrap()
}

fn question() -> DomainState {
    let mut state = fixture();
    state.interactions.retain(|id, _| id.0 == "i-1");
    state.tasks.get_mut(&"t-1".into()).unwrap().title = "Nueva pantalla de la despensa".into();
    let question = state.interactions.get_mut(&"i-1".into()).unwrap();
    question.payload = InteractionPayload::Question {
        options: vec![
            option("list", "Lista", "Todo en filas, ordenado por caducidad. Caben diez alimentos sin desplazar."),
            option("cards", "Tarjetas", "Dos por fila, con dibujo. Se reconocen antes, pero solo caben seis."),
            option("calendar", "Calendario", "Agrupado por el día en que caduca. Dice qué gastar primero, pero cuesta más encontrar un alimento concreto."),
        ],
        answer: None,
    };
    question.attachments = DESIGNS.iter().map(|(name, digest, bytes)| AttachmentRef {
        id: (*name).into(), name: (*name).into(), content_digest: (*digest).into(), content_reference: format!("files/{digest}.png"), bytes: *bytes,
    }).collect();
    let mut card = CardSpec::new(CardKind::Decide, "Diseño de la despensa").needing("Elige el diseño de la despensa")
        .why("Hay tres formas de ordenar la pantalla nueva, y la que elijas es la que se construye.");
    card.content = Some(CardContent { kind: ContentKind::Options, summary: None, body: CONTENT.into() });
    card.recommended = Some("calendar".into());
    question.card = card;
    state
}

/// `ALONDRA_GOLDEN_OUT=<dir>` writes there the three files instead of comparing them.
#[test]
fn the_question_with_three_designs_the_clients_draw_matches_its_golden() {
    for (client, name, stored) in [
        (Client::Ios, "ios", include_str!("../../../fixtures/views/card-catalog/design-choices-ios.json")),
        (Client::Mac, "mac", include_str!("../../../fixtures/views/card-catalog/design-choices-mac.json")),
        (Client::Tui, "tui", include_str!("../../../fixtures/views/card-catalog/design-choices-tui.json")),
    ] {
        let view = render(&question(), &LiveSnapshot::default(), client, Lang::Es, "card:i-1", "2026-10-15T10:00:00Z");
        let drawn: Vec<(String, AttachmentKind)> = view.sections.iter().flat_map(|section| &section.items)
            .filter_map(|item| match item { Item::Card(card) => Some(card), _ => None })
            .flat_map(|card| card.attachments.iter().map(|attachment| (attachment.name.clone(), attachment.kind)))
            .collect();
        assert_eq!(drawn, DESIGNS.map(|(name, _, _)| (name.to_owned(), AttachmentKind::Image)), "{name}");
        let shown = json!([{ "name": "pregunta", "view": view }]);
        if let Ok(dir) = std::env::var("ALONDRA_GOLDEN_OUT") {
            std::fs::write(std::path::Path::new(&dir).join(format!("design-choices-{name}.json")), format!("{}\n", serde_json::to_string_pretty(&shown).unwrap())).unwrap();
        } else {
            assert_eq!(shown, serde_json::from_str::<Value>(stored).unwrap(), "{name}");
        }
    }
}
