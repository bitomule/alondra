use super::*;

// spec: task-specs-screen/large-maps/too-large-is-refused [unit]
#[tokio::test]
async fn a_change_whose_map_cannot_fit_is_refused_when_it_is_proposed() {
    for command in [proposing as fn(Vec<SpecFile>) -> Command, amending] {
        let (fixture, _) = working(too_large()).await;
        let before = fixture.domain.state().unwrap();
        let refused = call(&fixture, command(vec![sourced(SPEC, DRAFT)])).unwrap_err();
        assert_eq!(refused.code, "specs_too_large");
        let size = refused.message.split_once("takes ").and_then(|(_, rest)| rest.split_once(" KB")).and_then(|(size, _)| size.parse::<usize>().ok());
        assert!(size.is_some_and(|size| size > 700), "the size of the map: {}", refused.message);
        assert!(refused.message.contains("limit is 700 KB") && refused.message.contains("in parts"), "{}", refused.message);
        assert_eq!(fixture.domain.state().unwrap().revision, before.revision, "nothing is held and no card is raised");
    }
}
