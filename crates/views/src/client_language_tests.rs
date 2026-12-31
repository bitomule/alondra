// implements: disk-gate
use super::*;
use alondra_domain_model::{CardKind, CardSpec, CardType, InboxCard, NodePauseKind, Reader, SystemCard, SystemCardKind};

/// Data the system actually keeps in these cards; prose belongs to the final view.
pub(super) fn system_fixture(kind: SystemCardKind) -> DomainState {
    use SystemCardKind as K;
    let mut state = fixture();
    state.tasks.get_mut(&"t-1".into()).unwrap().title = "Publicar la versión".into();
    let mut interaction = state.interactions[&"i-1".into()].clone();
    state.interactions.clear();
    let (system, body) = match kind {
        K::NodePause => (SystemCard::NodePause { pause: NodePauseKind::User, since: 0 }, String::new()),
        K::OverPace => (SystemCard::OverPace { day: "2026-11-07".into() }, alondra_core::usage::PaceCard { accounts: vec![alondra_core::usage::PaceAccount { name: "Claude".into(),
            stand: alondra_core::usage::PaceStand::SpentShare { today_spent: 20, today_share: 10, week_left: 50 } }] }.to_body()),
        K::PaceResume => (SystemCard::PaceResume { day: "2026-11-07".into() }, String::new()),
        K::Machine => (SystemCard::Machine, alondra_core::machine_incident::MachineCard {
            cause: alondra_core::machine_incident::MachineCause::Disk, disk_free: 1_000_000_000, nodes: vec![], reason: None,
            resource: None, minutes: None, still: false, purgeable: 0, wired: 0, swap: 0, others: vec![],
        }.to_body()),
        K::LocalNetwork => (SystemCard::LocalNetwork, alondra_domain_model::local_network_card::LocalNetworkCard { launcher: true, still: false }.to_body()),
        K::ReportHeld => (SystemCard::ReportHeld { report: "r-20261120-1a2b3c4d".into() }, alondra_domain_model::report_held_card::ReportHeldCard {
            report: "r-20261120-1a2b3c4d".into(), saved: "ana/informes".into(), current: "ana/otros".into(), refused: None,
        }.to_body()),
        K::CapabilityCapacity => (SystemCard::CapabilityCapacity, alondra_domain_model::capability_capacity_card::CapabilityCapacityCard { live: 4096, limit: 4096 }.to_body()),
        K::McpWait => (SystemCard::McpWait, serde_json::to_string(&alondra_domain_model::McpServerKey { name: "example".into(), url: None }).unwrap()),
        K::ClaudeSignedOut => (SystemCard::ClaudeSignedOut, String::new()),
        K::ClaudeOutage => (SystemCard::ClaudeOutage { quiet: false, detail: None, said: None }, String::new()),
        K::ClaudeUsage => (SystemCard::ClaudeUsage { resets_at: None }, String::new()),
        K::HostLost => (SystemCard::HostLost { signed_out: false }, String::new()),
        K::SessionNeverStarts => (SystemCard::SessionNeverStarts { account: "Work".into() }, String::new()),
        K::WorktreeUnrecoverable => (SystemCard::WorktreeUnrecoverable, "Fatal: invalid reference: worktree-t-1".into()),
        K::NewSessionCancelled => (SystemCard::NewSessionCancelled, "could not prepare the handover".into()),
        K::LaunchRefusedAnew => (SystemCard::LaunchRefusedAnew { cause: alondra_domain_model::RefusedLaunchCause::StartupDataTooLarge }, "Alondra did not launch its host: its startup data exceeds 256 KiB".into()),
        K::ToolsBlocked => (SystemCard::ToolsBlocked, String::new()),
        K::TurnEnded => (SystemCard::TurnEnded, String::new()),
        K::SessionEnded => (SystemCard::SessionEnded, String::new()),
        K::HandoffDoubt => (SystemCard::HandoffDoubt, String::new()),
        K::DecisionCancelled => (SystemCard::DecisionCancelled, String::new()),
        K::Dropped => (SystemCard::Dropped, String::new()),
        K::Unheard => (SystemCard::Unheard, String::new()),
        K::EndedUnanswered => {
            let mut question = interaction.clone();
            question.id = "earlier".into();
            question.card = CardSpec::new(CardKind::Decide, "¿Qué base de datos usamos?");
            state.interactions.insert(question.id.clone(), question);
            (SystemCard::EndedUnanswered { question: "earlier".into() }, String::new())
        }
        K::StartProblem => (SystemCard::StartProblem, serde_json::to_string(&alondra_domain_model::StartProblem::NodeClosed).unwrap()),
        K::PostMergeProblem => (SystemCard::PostMergeProblem, "Sigue publicando".into()),
        K::CloseProblem => (SystemCard::CloseProblem, alondra_domain_model::close_problem::CloseProblem {
            title: "Publicar la versión".into(), cancelled: false, stop: alondra_domain_model::close_problem::CloseStop::Working, detail: String::new(),
        }.to_body()),
        K::MergedUnproven => (SystemCard::MergedUnproven, alondra_domain_model::close_problem::MergedUnproven {
            title: "Publicar la versión".into(), pull_requests: vec!["example/repo#12".into()], points: vec!["2".into(), "3".into()], undone: vec![], discard: vec![],
        }.to_body()),
        K::DiscardWorktrees => (SystemCard::DiscardWorktrees, alondra_domain_model::discard_worktrees::DiscardWorktrees { tasks: vec![
            alondra_domain_model::discard_worktrees::CancelledWorktree { task_id: "t-1".into(), title: "Publicar la versión".into(), files: 1, paths: vec!["src/main.rs".into()], holds: vec![] },
        ] }.to_body()),
        K::OpenPrDelivery => (SystemCard::OpenPrDelivery, alondra_domain_model::open_pr_delivery::OpenPrDelivery {
            title: "Publicar la versión".into(), repository: "example/repo".into(), number: 12,
            readiness: alondra_domain_model::open_pr_delivery::PrReadiness::Ready, result: None,
        }.to_body()),
        K::LaunchProblem => (SystemCard::LaunchProblem { run: "run".into() }, "No se pudo abrir la carpeta de trabajo".into()),
        K::BatchProblem => (SystemCard::BatchProblem { run: "run".into() }, alondra_domain_model::orchestrator_batch::BatchProblem {
            stop: alondra_domain_model::orchestrator_batch::BatchStop::Interrupted, calls: vec![], subjects: vec![], error: String::new(),
        }.to_body()),
        K::StuckProblem => (SystemCard::StuckProblem, alondra_domain_model::orchestrator_cards::StuckProblem { failures: 3, error: String::new() }.to_body()),
        K::RequestDone => (SystemCard::RequestDone, alondra_domain_model::request_outcome::DoneCard {
            request_id: "r-1".into(), request: None, withdrawn: false, summary: None, tasks: vec![alondra_domain_model::request_outcome::DoneTask {
                id: "t-1".into(), title: "Publicar la versión".into(), cancelled: false, pr: Some(12), absorbed_into: None, pending: false, prs: vec![],
                result: Some("La 1.2, build 34, ya está en TestFlight.".into()), headline: Some("Subida la versión 1.2 a TestFlight".into()),
            }],
        }.to_body()),
        K::RequestTasks => (SystemCard::RequestTasks, alondra_domain_model::request_outcome::TasksCard {
            request_id: "r-1".into(), more: false, tasks: vec![alondra_domain_model::request_outcome::AnnouncedTask {
                id: "t-1".into(), title: "Publicar la versión".into(), priority: Default::default(), after: vec![],
            }],
        }.to_body()),
        K::Inbox => (SystemCard::Inbox { about: InboxCard::UnsplitProblem, subject: "r-1".into(), number: 1 },
            alondra_domain_model::orchestrator_cards::UnsplitProblem { request_id: "r-1".into(), title: "Publicar la versión".into() }.to_body()),
        K::SpecChange => (SystemCard::SpecChange, alondra_domain_model::spec_card::SpecCard::Decision { task: "t-1".into(), id: "keep".into() }.to_body()),
        K::Stalled | K::RefusedCards | K::Unknown => panic!("{kind:?} is not a client card"),
    };
    interaction.author = Author::System;
    interaction.system_card = Some(system);
    interaction.body = body;
    interaction.card = CardSpec::new(CardType::System(kind).contract().kinds[0], stored_title(kind));
    interaction.payload = if CardType::System(kind).contract().response == alondra_domain_model::Response::Reads {
        InteractionPayload::Information { read_by: BTreeSet::new() }
    } else {
        InteractionPayload::Question { options: fixture_options(kind, &interaction.body), answer: None }
    };
    interaction.blocking = !matches!(&interaction.payload, InteractionPayload::Information { .. });
    if matches!(kind, K::SessionNeverStarts | K::WorktreeUnrecoverable | K::NewSessionCancelled | K::LaunchRefusedAnew) {
        interaction.card = CardSpec::new(CardKind::Problem, stored_title(kind)).why("Alondra started a new session with all its context and Claude did not start in 4 tries in a row on the account “Work”.")
            .content(alondra_domain_model::ContentKind::Diagnosis, &interaction.body);
    }
    if kind == K::HostLost {
        interaction.payload = InteractionPayload::Question { options: vec![QuestionOption {
            id: alondra_domain_model::RETAKE.into(), label: alondra_domain_model::RETAKE_LABEL.into(), description: None,
        }], answer: None };
    }
    if kind == K::Unheard { interaction.body = interaction.card.need.clone(); }
    if kind == K::PostMergeProblem {
        interaction.card = CardSpec::new(CardKind::Problem, "Decide whether to close the session")
            .why("Its node says it still works after the merge and does not answer.")
            .content(alondra_domain_model::ContentKind::Diagnosis, &interaction.body);
    }
    if kind == K::LaunchProblem {
        interaction.card = CardSpec::new(CardKind::Problem, "Scheduled task \"Publicar la versión\" could not start")
            .why("No se pudo abrir la carpeta de trabajo")
            .content(alondra_domain_model::ContentKind::Diagnosis, &interaction.body);
    }
    if kind == K::OpenPrDelivery {
        interaction.payload = InteractionPayload::Delivery {
            targets: vec![], is_final: true, acceptance: None, feedback: vec![],
        };
        state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = Some(interaction.id.clone());
    }
    if kind == K::NodePause {
        interaction.card = CardSpec::new(CardKind::Decide, "Resume “Publicar la versión”");
    }
    state.interactions.insert(interaction.id.clone(), interaction);
    state
}

fn fixture_options(kind: SystemCardKind, body: &str) -> Vec<QuestionOption> {
    use SystemCardKind::*;
    let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
    match kind {
        NodePause => vec![option(alondra_domain_model::NODE_PAUSE_RESUME, "Resume")],
        OverPace => vec![option("pause_until_tomorrow", "Pause until tomorrow"), option("keep_going", "Keep going")],
        PaceResume => vec![option("resume_now", "Resume now"), option("stay_paused", "Stay paused")],
        Machine => vec![option(alondra_core::machine_incident::MACHINE_FIXED_OPTION, alondra_core::machine_incident::MACHINE_FIXED_LABEL)],
        LocalNetwork => vec![option(alondra_domain_model::local_network_card::LOCAL_NETWORK_ALLOWED_OPTION, alondra_domain_model::local_network_card::LOCAL_NETWORK_ALLOWED_LABEL)],
        ReportHeld => alondra_domain_model::report_held_card::ReportHeldCard::from_body(body).unwrap().options(),
        CapabilityCapacity => vec![option(alondra_domain_model::capability_capacity_card::CHECK_AGAIN_OPTION, alondra_domain_model::capability_capacity_card::CHECK_AGAIN_LABEL)],
        McpWait => vec![option(alondra_domain_model::MCP_GO_ON_WITHOUT, "Go on without example")],
        ClaudeSignedOut => vec![option(alondra_domain_model::SIGNED_IN, alondra_domain_model::SIGNED_IN_LABEL)],
        SessionNeverStarts => vec![
            QuestionOption { id: format!("{}claude/personal", alondra_domain_model::MOVE_TO_PREFIX), label: "Move to “Personal”".into(),
                description: Some("The task goes on in a new session on that account, with all its context".into()) },
            QuestionOption { id: alondra_domain_model::CANCEL_TASK.into(), label: alondra_domain_model::CANCEL_TASK_LABEL.into(), description: Some("The task ends and its execution is closed".into()) },
        ],
        WorktreeUnrecoverable | NewSessionCancelled | LaunchRefusedAnew => vec![QuestionOption { id: alondra_domain_model::CANCEL_TASK.into(), label: alondra_domain_model::CANCEL_TASK_LABEL.into(), description: Some("The task ends and its execution is closed".into()) }],
        ToolsBlocked => vec![option(alondra_domain_model::TRY_TOOLS_AGAIN, alondra_domain_model::TRY_TOOLS_AGAIN_LABEL)],
        ClaudeOutage | ClaudeUsage => vec![option(alondra_domain_model::TRY_NOW, alondra_domain_model::TRY_NOW_LABEL)],
        PostMergeProblem => vec![option(alondra_domain_model::POST_MERGE_CLOSE, "Close the node"), option(alondra_domain_model::POST_MERGE_LEAVE, "Leave it")],
        LaunchProblem => vec![option(alondra_domain_model::LAUNCH_RETRY_OPTION, "Try again"), option("seen", "Skip it")],
        StartProblem => alondra_domain_model::start_problem::options(&alondra_domain_model::start_problem::from_body(body).unwrap(), Lang::En),
        CloseProblem => alondra_domain_model::close_problem::CloseProblem::from_body(body).unwrap().options().0,
        MergedUnproven => alondra_domain_model::close_problem::MergedUnproven::from_body(body).unwrap().options(),
        DiscardWorktrees => alondra_domain_model::discard_worktrees::DiscardWorktrees::from_body(body).unwrap().options().0,
        BatchProblem => vec![option(alondra_domain_model::orchestrator_batch::BATCH_CONTINUE, alondra_domain_model::orchestrator_batch::BATCH_CONTINUE_LABEL), option(alondra_domain_model::orchestrator_batch::BATCH_RETRY, alondra_domain_model::orchestrator_batch::BATCH_RETRY_LABEL)],
        StuckProblem => vec![option(alondra_domain_model::orchestrator_cards::STUCK_RETRY, alondra_domain_model::orchestrator_cards::STUCK_RETRY_LABEL)],
        Inbox => vec![option(alondra_domain_model::orchestrator_cards::UNSPLIT_RETRY, alondra_domain_model::orchestrator_cards::UNSPLIT_RETRY_LABEL)],
        SpecChange => alondra_domain_model::spec_card::SpecCard::from_body(body).unwrap().options(Lang::En),
        _ => vec![option(alondra_domain_model::CARRY_ON, alondra_domain_model::CARRY_ON_LABEL)],
    }
}

fn stored_title(kind: SystemCardKind) -> &'static str {
    use SystemCardKind::*;
    match kind {
        NodePause => "Resume “Publicar la versión”",
        OverPace => "Today is over its share of the weekly Claude usage",
        PaceResume => "Resume Claude work now?",
        Machine => "The disk is nearly full",
        LocalNetwork => "Allow Alondra to use this Mac's local network",
        ReportHeld => "Report r-20261120-1a2b3c4d is not being sent: report.repo changed",
        CapabilityCapacity => "New tasks can't start: Alondra has no room for another node",
        McpWait => "Sign in to example: a task waits for it",
        ClaudeSignedOut => "Sign in to Claude outside Alondra",
        ClaudeOutage => "Claude's API is failing: a task waits",
        ClaudeUsage => "Claude's usage limit is reached: a task waits",
        HostLost => "“Publicar la versión” stopped: Alondra could not resume its session",
        SessionNeverStarts => "“Publicar la versión” stopped: Claude does not start even in a new session",
        WorktreeUnrecoverable => "“Publicar la versión” stopped: its work folder was deleted and could not be recreated",
        ToolsBlocked => "This Antigravity account does not let nodes use Alondra's tools",
        NewSessionCancelled => "“Publicar la versión” stopped: a new session could not be started",
        LaunchRefusedAnew => "“Publicar la versión” stopped: its host does not start even in a new session",
        TurnEnded => "“Publicar la versión” stopped without delivering or asking: tell it how to go on",
        SessionEnded => "“Publicar la versión” was interrupted when its session closed: tell it how to go on",
        HandoffDoubt => "“Publicar la versión” closed before confirming it read your message: send it again?",
        DecisionCancelled => "“Publicar la versión” stopped waiting for your decision: tell it how to go on",
        Dropped => "Claude didn't get to read your message",
        Unheard => "“Publicar la versión” stopped without a word",
        EndedUnanswered => "You no longer need to answer",
        StartProblem => "Relaunch “Publicar la versión” or cancel it",
        PostMergeProblem => "Decide whether to close the session",
        CloseProblem => "Alondra can't close the session of “Publicar la versión”",
        MergedUnproven => "Close or resume “Publicar la versión”: its work is merged",
        DiscardWorktrees => "Delete the worktree of “Publicar la versión”?",
        OpenPrDelivery => "Review PR #12 of “Publicar la versión”",
        LaunchProblem => "Scheduled task \"Publicar la versión\" could not start",
        BatchProblem => "Alondra stopped halfway through handling your requests",
        StuckProblem => "Alondra cannot finish processing your requests",
        RequestDone => "Subida la versión 1.2 a TestFlight",
        RequestTasks => "I created the task for your request",
        Inbox => "“Publicar la versión” was not turned into tasks",
        SpecChange => "Accept the decision “keep”?",
        Stalled | RefusedCards | Unknown => unreachable!("internal cards have no client fixture"),
    }
}

// The outage card says what failed, this Mac's way to the API or the API itself, from Claude
// Code's code of the error, and quotes Claude Code's own words.
#[test]
fn an_outage_card_names_its_cause_and_quotes_claude_code() {
    let card = |detail: Option<&str>, said: Option<&str>, lang: Lang| {
        let mut state = system_fixture(SystemCardKind::ClaudeOutage);
        state.interactions.get_mut(&"i-1".into()).unwrap().system_card =
            Some(SystemCard::ClaudeOutage { quiet: false, detail: detail.map(Into::into), said: said.map(Into::into) });
        let view = render(&state, &LiveSnapshot::default(), Client::Ios, lang, "card:i-1", "");
        let card = card_of(&view);
        (card.title.clone(), card.why.clone().unwrap_or_default())
    };
    let offline = "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)";
    let (title, why) = card(Some("connection_failed"), Some(offline), Lang::Es);
    assert_eq!(title, "Este Mac no llega a la API de Claude: una tarea espera");
    assert_eq!(why, format!("Claude dice: «{offline}». Revisa la conexión a internet y el DNS de este Mac. Alondra prueba una tarea cada 2 minutos; cuando Claude responda, siguen todas."));
    let (title, why) = card(Some("connection_failed"), Some(offline), Lang::En);
    assert_eq!(title, "This Mac cannot reach Claude's API: a task waits");
    assert!(why.starts_with(&format!("Claude says: “{offline}”. Check this Mac's internet connection and DNS.")), "{why}");
    let overloaded = "API Error: 529 Overloaded";
    let (title, why) = card(Some("overloaded"), Some(overloaded), Lang::Es);
    assert_eq!(title, "La API de Claude falla: una tarea espera");
    assert_eq!(why, format!("Claude dice: «{overloaded}». Volvió a fallar cuando Alondra lo reintentó. Alondra prueba una tarea cada 2 minutos; cuando Claude responda, siguen todas."));
    let (title, why) = card(None, None, Lang::Es);
    assert_eq!((title.as_str(), why.as_str()), ("La API de Claude falla: una tarea espera",
        "Volvió a fallar cuando Alondra lo reintentó. Alondra prueba una tarea cada 2 minutos; cuando Claude responda, siguen todas."), "a card stored before Claude Code's words were kept");
    let (_, why) = card(None, Some(&"x".repeat(400)), Lang::En);
    assert!(why.len() < 400, "Claude Code's words are clipped: {why}");
}

#[test]
fn every_client_visible_system_card_is_worded_in_the_viewers_language() {
    let mut failures = vec![];
    for kind in SystemCardKind::ALL {
        if !CardType::System(kind).contract().readers.contains(&Reader::User) { continue; }
        let state = system_fixture(kind);
        if kind == SystemCardKind::NodePause {
            let index = alondra_domain_model::ReadIndex::build(&state);
            assert!(index.waiting().iter().all(|item| item.id != "interaction:i-1"), "the task row carries the pause; its backing card never waits for the user");
            continue;
        }
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let english = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
            let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, "card:i-1", "");
            let (english, spanish) = (card_of(&english), card_of(&spanish));
            if english.title == spanish.title && kind != SystemCardKind::RequestDone {
                failures.push(format!("{kind:?} {client:?}: title stays English: {}", spanish.title));
            }
            if english.why.as_deref().is_some_and(|why| !why.is_empty()) && english.why == spanish.why
                && !matches!(kind, SystemCardKind::LaunchProblem)
            {
                failures.push(format!("{kind:?} {client:?}: explanation stays English: {:?}", spanish.why));
            }
            for action in english.actions.iter().chain(&english.more).filter(|action| action.option_id.is_some()) {
                if let Some(translated) = spanish.actions.iter().chain(&spanish.more).find(|translated| translated.option_id == action.option_id) {
                    if translated.label == action.label {
                        failures.push(format!("{kind:?} {client:?}: button stays English: {}", translated.label));
                    }
                    if action.description.is_some() && translated.description == action.description {
                        failures.push(format!("{kind:?} {client:?}: button explanation stays English: {:?}", translated.description));
                    }
                } else {
                    failures.push(format!("{kind:?} {client:?}: Spanish lost the {} action", action.label));
                }
            }
            match kind {
                SystemCardKind::RequestDone => assert_eq!(spanish.why.as_deref(), Some("Los cambios ya están fusionados: PR #12."), "{client:?}"),
                SystemCardKind::RequestTasks => assert_eq!(spanish.title, "He creado la tarea de tu petición", "{client:?}"),
                SystemCardKind::ClaudeUsage => assert!(spanish.title.contains("límite"), "{client:?}: {spanish:?}"),
                _ => {}
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// A card stored with the turn's internal code in its title never shows it.
#[test]
fn a_failed_turn_card_shows_no_internal_code() {
    for why in [alondra_domain_model::FAILED_WHY, alondra_domain_model::NATIVE_FAILED_WHY] {
        for lang in [Lang::En, Lang::Es] {
            let mut state = system_fixture(SystemCardKind::TurnEnded);
            let interaction = state.interactions.get_mut(&"i-1".into()).unwrap();
            interaction.card = CardSpec::new(CardKind::Decide, "The turn ended with an error (`success_is_error`): tell it how to go on").why(why);
            let view = render(&state, &LiveSnapshot::default(), Client::Ios, lang, "card:i-1", "");
            let card = card_of(&view);
            let shown = format!("{} {}", card.title, card.why.clone().unwrap_or_default());
            assert!(!shown.contains("success_is_error"), "{shown}");
        }
    }
}
