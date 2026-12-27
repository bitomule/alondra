use crate::delivery_captures::{AttachedFile, Content, Description, MOST_CAPTURES, evidence_patterns, read};

const BYTES_10_MB: u64 = 10 * 1024 * 1024;

fn description(body: &str) -> Description<'_> {
    Description { host: "github.com", repository: "ana/app", body }
}

fn png(name: &str) -> AttachedFile {
    AttachedFile { name: name.into(), bytes: 1024, content: Content::Image }
}

fn upload(name: &str, number: usize) -> String {
    format!("![{name}](https://github.com/user-attachments/assets/8733a0a1-a6c6-4bec-8c78-c7097ea7598{number:01x})\n")
}

fn uploads(names: &[String]) -> String {
    names.iter().enumerate().map(|(index, name)| upload(name, index % 16)).collect()
}

// spec: delivery-captures/gate/uploads-attached [unit]
#[test]
fn every_uploaded_image_is_attached_and_the_card_keeps_the_descriptions_order() {
    let names: Vec<String> = (0..39).map(|n| format!("shot-{n:02}.png")).collect();
    let mut attached: Vec<AttachedFile> = names.iter().map(|name| png(name)).collect();
    attached.reverse();
    let reading = read(description(&uploads(&names)), &attached, &[]);
    assert_eq!(reading.problems, Vec::<String>::new());
    assert_eq!(reading.captures, names);
}

// spec: delivery-captures/gate/upload-not-attached [unit]
#[test]
fn an_uploaded_image_the_delivery_does_not_attach_is_refused() {
    let reading = read(description(&upload("home-en-dark.png", 1)), &[png("other.png")], &[]);
    assert_eq!(reading.problems, ["The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result."]);
}

// spec: delivery-captures/gate/upload-without-name [unit]
#[test]
fn an_uploaded_image_without_alt_text_is_refused_with_its_position() {
    let body = format!("{}{}{}", upload("a.png", 1), upload("b.png", 2), upload("", 3));
    let reading = read(description(&body), &[png("a.png"), png("b.png")], &[]);
    assert_eq!(reading.problems, ["Image 3 of the pull request has no file name: write the file's name as its alt text."]);
}

// spec: delivery-captures/gate/repository-file-refused [unit]
#[test]
fn a_capture_linked_from_the_repository_is_refused_however_it_is_linked() {
    let sha = "8733a0a1a6c6abebd78c7097ea7598920ce2542d";
    let links = [
        "docs/captures/a.png".to_owned(),
        "https://github.com/ana/app/raw/feature/docs/captures/a.png".to_owned(),
        format!("https://github.com/ana/app/raw/{sha}/docs/captures/a.png"),
        "https://github.com/ana/app/blob/feature/docs/captures/a.png?raw=true".to_owned(),
        "https://raw.githubusercontent.com/ana/app/feature/docs/captures/a.png".to_owned(),
    ];
    for link in links {
        let reading = read(description(&format!("![a]({link})")), &[], &[]);
        assert_eq!(
            reading.problems,
            ["Captures do not go in the repository: docs/captures/a.png is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit."],
            "{link}"
        );
    }
}

// spec: delivery-captures/gate/spec-evidence-allowed [unit]
#[test]
fn the_evidence_of_a_spec_may_stay_in_the_repository() {
    let evidence = ["specs/billing/captures/*.png".to_owned()];
    let reading = read(description("![refund](specs/billing/captures/refund-en.png)"), &[], &evidence);
    assert_eq!(reading, Default::default());
}

// spec: delivery-captures/gate/other-images-ignored [unit]
#[test]
fn an_image_from_elsewhere_is_not_a_capture() {
    let reading = read(description("![build](https://img.shields.io/badge/build-passing-green.svg)"), &[], &[]);
    assert_eq!(reading, Default::default());
}

// spec: delivery-captures/gate/not-an-image [unit]
#[test]
fn an_attached_capture_that_is_not_an_image_is_refused() {
    let text = AttachedFile { name: "home.png".into(), bytes: 20, content: Content::NotAnImage };
    let reading = read(description(&upload("home.png", 1)), &[text], &[]);
    assert_eq!(reading.problems, ["home.png is not a PNG or JPEG image: upload and attach it as one of those."]);
}

// spec: delivery-captures/gate/too-large [unit]
#[test]
fn a_capture_over_ten_megabytes_is_refused_and_ten_megabytes_is_not() {
    let big = AttachedFile { name: "home.png".into(), bytes: BYTES_10_MB + 1, content: Content::Image };
    let reading = read(description(&upload("home.png", 1)), &[big], &[]);
    assert_eq!(reading.problems, ["home.png is larger than 10 MB: upload and attach a smaller file."]);
    let exact = AttachedFile { name: "home.png".into(), bytes: BYTES_10_MB, content: Content::Image };
    assert!(read(description(&upload("home.png", 1)), &[exact], &[]).problems.is_empty());
}

// spec: delivery-captures/gate/at-most-100 [unit]
#[test]
fn at_most_a_hundred_captures() {
    for (count, problems) in [(MOST_CAPTURES, vec![]), (MOST_CAPTURES + 1, vec!["The delivery has 101 captures; at most 100: remove some from the pull request and from the final result.".to_owned()])] {
        let names: Vec<String> = (0..count).map(|n| format!("shot-{n:03}.png")).collect();
        let attached: Vec<AttachedFile> = names.iter().map(|name| png(name)).collect();
        let reading = read(description(&uploads(&names)), &attached, &[]);
        assert_eq!(reading.problems, problems);
        assert_eq!(reading.captures.len(), count);
    }
}

// spec: delivery-captures/gate/provider-without-uploads [unit]
#[test]
fn a_description_that_names_captures_without_showing_them_takes_the_attached_order() {
    let body = "Captures, seen in Alondra: home-en-light.png, home-en-dark.png, home-es-light.png, home-es-dark.png";
    let attached = ["home-es-dark.png", "home-en-light.png", "home-es-light.png", "home-en-dark.png"].map(png);
    let reading = read(description(body), &attached, &[]);
    assert_eq!(reading.problems, Vec::<String>::new());
    assert_eq!(reading.captures, ["home-es-dark.png", "home-en-light.png", "home-es-light.png", "home-en-dark.png"]);
}

fn stored(n: usize) -> crate::AttachmentRef {
    crate::AttachmentRef { id: format!("shot-{n:03}.png"), name: format!("shot-{n:03}.png"), content_digest: "0".repeat(64), content_reference: format!("files/shot-{n:03}.png"), bytes: BYTES_10_MB }
}

// spec: delivery-captures/gate/at-most-100 [unit]
#[test]
fn a_final_delivery_may_carry_a_hundred_captures_of_ten_megabytes() {
    let hundred: Vec<_> = (0..MOST_CAPTURES).map(stored).collect();
    assert!(crate::AttachmentRef::validate_list(&hundred).is_ok());
}

const BOUNDARY: &str = include_str!("../../../specs/delivery-captures/boundary.toml");

// spec: delivery-captures/boundary/depends-on-no-component [unit]
#[test]
fn the_captures_check_depends_on_no_component() {
    let named: Vec<&str> = BOUNDARY.lines().filter(|line| line.starts_with("depends") && !line.ends_with("= []")).collect();
    assert_eq!(named, Vec::<&str>::new());
}

// spec: delivery-captures/gate/spec-evidence-allowed [unit]
#[test]
fn the_evidence_lines_of_a_feature_name_its_patterns_and_a_quoted_example_does_not() {
    let feature = "@spec:billing.captures\nFeature: Refunds\n\n  @id:refund @look\n  Scenario: The sheet shows the refund\n    Evidence: specs/billing/captures/*.png\n    Criteria: it shows 20 EUR\n    Given this text:\n      \"\"\"\n      Evidence: docs/quoted/*.png\n      \"\"\"\n    When it is drawn\n    Then it shows 20 EUR\n";
    assert_eq!(evidence_patterns(feature), ["specs/billing/captures/*.png"]);
}
