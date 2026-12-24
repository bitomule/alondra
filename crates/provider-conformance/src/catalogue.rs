// implements: antigravity/conformance
//! The scenarios and the divergences between adapters known today.
use crate::Provider;
use alondra_provider_contract::Capability;

pub struct Scenario {
    pub name: &'static str,
    pub needs: &'static [Capability],
    /// The neutral facts every provider must produce, in order.
    pub expected: &'static [&'static str],
    claude: Option<&'static str>,
    codex: Option<&'static str>,
    antigravity: Option<&'static str>,
}
impl Scenario {
    pub fn transcript(&self, provider: Provider) -> Option<&'static str> {
        match provider {
            Provider::Claude => self.claude,
            Provider::Codex => self.codex,
            Provider::Antigravity => self.antigravity,
        }
    }
}

/// A difference between what a provider produces and what is expected, known and explained.
pub struct KnownDivergence {
    pub scenario: &'static str,
    pub provider: Provider,
    pub cause: &'static str,
    /// The neutral facts the provider produces instead, exactly.
    pub actual: &'static [&'static str],
}

macro_rules! transcripts {
    ($name:literal) => {
        (
            Some(include_str!(concat!("../transcripts/claude/", $name, ".jsonl"))),
            Some(include_str!(concat!("../transcripts/codex/", $name, ".jsonl"))),
            Some(include_str!(concat!("../transcripts/antigravity/", $name, ".jsonl"))),
        )
    };
}

pub(crate) const fn scenario(
    name: &'static str,
    needs: &'static [Capability],
    (claude, codex, antigravity): (Option<&'static str>, Option<&'static str>, Option<&'static str>),
    expected: &'static [&'static str],
) -> Scenario {
    Scenario { name, needs, expected, claude, codex, antigravity }
}

pub const SCENARIOS: &[Scenario] = &[
    scenario("simple-turn", &[Capability::OfferInput], transcripts!("simple-turn"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "TurnEnded(T1, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    scenario("several-turns", &[Capability::OfferInput], transcripts!("several-turns"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "TurnEnded(T1, Completed, reusable)",
        "Reconciled(idle, live=[])",
        "InputHeld(input-2)",
        "TurnStarted(T2, input-2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    scenario("input-during-turn", &[Capability::OfferInput], transcripts!("input-during-turn"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "InputHeld(input-2)",
        "ModelAnswered",
        "TurnEnded(T1, Completed, reusable)",
        "TurnStarted(T2, input-2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    scenario("interrupt", &[Capability::OfferInput, Capability::Interrupt], transcripts!("interrupt"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "TurnEnded(T1, Interrupted, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    scenario("process-dies-then-resume", &[Capability::OfferInput, Capability::ResumeAfterRestart], transcripts!("process-dies-then-resume"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "HostEnded",
        "InputHeld(input-2)",
        "TurnStarted(T2, input-2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    // Regression of 04f2a705e: an input the provider finished before its turn's result named it
    // again was taken again, and the next turn the provider opened by itself was lost whole.
    scenario("finished-input-not-taken-again", &[Capability::OfferInput], transcripts!("finished-input-not-taken-again"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "TurnEnded(T1, Completed, reusable)",
        "Reconciled(idle, live=[])",
        "TurnUnprompted(T2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    // Regression of d41881d84 (#185): an input counts as taken only when the provider names it;
    // a turn that ends without naming it drops it.
    scenario("consumed-input-named-by-provider", &[Capability::OfferInput], transcripts!("consumed-input-named-by-provider"), &[
        "Available",
        "InputHeld(input-1)",
        "InputDropped(input-1)",
        "Reconciled(idle, live=[])",
    ]),
    scenario("decisions", &[Capability::OfferInput, Capability::Decisions], transcripts!("decisions"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "Asked(D1, E1, Permission, live)",
        "Settled(E1, answered, continued)",
        "Asked(D2, E2, Question, message)",
        "Settled(E2, unanswered, continued)",
        "TurnEnded(T1, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    // Regressions of 7a23ad13b (#10) and 3f4775ac9 (#145): a turn the usage limit ends says so,
    // with when the limit resets.
    scenario("usage-limit-reset", &[Capability::OfferInput], transcripts!("usage-limit-reset"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "Usage(session used=10000 exhausted resets=1790202000000)",
        "TurnEnded(T1, ApiFailed(rate_limit, status=429, resets=1790202000), reusable)",
        "Reconciled(idle, live=[])",
    ]),
    // A decision a turn asks is open when the native process dies: one the provider answers as a
    // message outlives the process, so the resumed session is never asked it again and the
    // decision is never settled by the process that died.
    scenario("decision-survives-restart", &[Capability::OfferInput, Capability::Decisions, Capability::ResumeAfterRestart], transcripts!("decision-survives-restart"), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "Asked(D1, E1, Question, message)",
        "HostEnded",
        "InputHeld(input-2)",
        "TurnStarted(T2, input-2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
    // A session moved to another account of its provider goes on in a new host: only a provider
    // that keeps no history per account resumes it; another hands its context to a new session.
    scenario("resume-on-other-account", &[Capability::OfferInput, Capability::ResumeAfterRestart, Capability::ResumeOnOtherAccount], (Some(include_str!("../transcripts/claude/resume-on-other-account.jsonl")), None, None), &[
        "Available",
        "InputHeld(input-1)",
        "TurnStarted(T1, input-1)",
        "ModelAnswered",
        "TurnEnded(T1, Completed, reusable)",
        "Reconciled(idle, live=[])",
        "HostEnded",
        "InputHeld(input-2)",
        "TurnStarted(T2, input-2)",
        "ModelAnswered",
        "TurnEnded(T2, Completed, reusable)",
        "Reconciled(idle, live=[])",
    ]),
];

pub const DIVERGENCES: &[KnownDivergence] = &[
    KnownDivergence {
        scenario: "usage-limit-reset",
        provider: Provider::Codex,
        cause: "the Codex normalizer disguises usageLimitExceeded as Claude's error (rate_limit, 429) with no reset \
                (provider-codex normalizer.rs failed_outcome) and reads no usage window from the thread: Codex's limits \
                come only from polling account/rateLimits/read",
        actual: &[
            "Available",
            "InputHeld(input-1)",
            "TurnStarted(T1, input-1)",
            "TurnEnded(T1, ApiFailed(rate_limit, status=429, resets=none), reusable)",
            "Reconciled(idle, live=[])",
        ],
    },
    KnownDivergence {
        scenario: "usage-limit-reset",
        provider: Provider::Antigravity,
        cause: "agy says the quota ran out as an agent message and answers the prompt end_turn without any usage \
                (measured on agy 1.6.1), and ACP carries no usage window, so no Usage fact is reported: the reset comes from the session's log",
        actual: &[
            "Available",
            "InputHeld(input-1)",
            "TurnStarted(T1, input-1)",
            "ModelAnswered",
            "TurnEnded(T1, ApiFailed(rate_limit, status=429, resets=1790202000), reusable)",
            "Reconciled(idle, live=[])",
        ],
    },
];
