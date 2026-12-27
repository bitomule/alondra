// implements: mcp-sign-in/woken-host
// implements: mcp-sign-in/connect-while-opening
//! What the MCP servers screen and the cards that wait for a server speak in: the checks and
//! deletions this daemon ran, what Connect, Reconnect and Sign out act on, and why a server is not
//! deleted. The engine runs them; the server only reads and words them.
use alondra_domain_model::{InteractionId, MCP_SERVER_PREFIX};
use alondra_foundation::McpOrigin;
use alondra_foundation::locks::Poisonable as _;
use alondra_view_model::{LiveMcpProbe, LiveMcpRemoval};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What the MCP servers screen knows beyond the domain while this daemon runs: each check, and the
/// servers the user deleted (`mcp_remove`).
#[derive(Default)]
pub struct McpProbes {
    /// A holder that panics leaves it whole, so it is recovered: a live view of each project's
    /// check that the next probe writes again.
    probes: Mutex<BTreeMap<String, LiveMcpProbe>>,
    /// A holder that panics leaves it whole, so it is recovered: a retain and a push of removal
    /// notes for the live screen.
    removed: Mutex<Vec<LiveMcpRemoval>>,
}

impl McpProbes {
    pub fn snapshot(&self) -> BTreeMap<String, LiveMcpProbe> {
        self.probes.lock_or_recover("the MCP probes").clone()
    }

    pub fn removals(&self) -> Vec<LiveMcpRemoval> {
        self.removed.lock_or_recover("the MCP removals").clone()
    }

    /// Keeps that the user deleted a server: of `project`'s own settings, or of their own for every
    /// project. The checks that found it there no longer list it.
    pub fn removed(&self, removal: LiveMcpRemoval, project: Option<&str>) {
        for (checked, probe) in self.probes.lock_or_recover("the MCP probes").iter_mut() {
            let origin = match project {
                None => McpOrigin::UserSettings,
                Some(project) if project == checked => McpOrigin::LocalSettings,
                Some(_) => continue,
            };
            if let LiveMcpProbe::Checked { servers, .. } = probe {
                servers.retain(|server| !removal.key.names(server) || server.traits.origin != origin);
            }
        }
        let mut removed = self.removed.lock_or_recover("the MCP removals");
        removed.retain(|kept| kept.key != removal.key);
        removed.push(removal);
    }

    /// Marks the project as being checked, unless it already is.
    pub fn begin(&self, project: &str) -> bool {
        let mut probes = self.probes.lock_or_recover("the MCP probes");
        if matches!(probes.get(project), Some(LiveMcpProbe::Checking)) {
            return false;
        }
        probes.insert(project.to_owned(), LiveMcpProbe::Checking);
        true
    }

    pub fn finish(&self, project: &str, probe: LiveMcpProbe) {
        self.probes.lock_or_recover("the MCP probes").insert(project.to_owned(), probe);
    }
}

/// What Connect hands the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    /// The user signs in at `url`; with a `port` the browser then comes back to
    /// `http://localhost:<port>/callback`, Claude's listener on the Mac, and on another device the
    /// client listens on that port of its own or the user pastes where it came back to.
    Browser { server: String, url: String, port: Option<u16> },
    /// Claude's stored sign-in works: nothing to do in a browser.
    Connected { server: String },
    /// Claude is still opening the sign-in: a node that rested starts its host and its Claude first.
    /// Connect again gives its page as soon as Claude opened it, without asking Claude again.
    Opening { server: String },
}

/// How long a sign-in Claude was asked to open counts as being opened: a node that rested takes its
/// host back and resumes its session first, which a loaded Mac makes slow (the SDK owner gives a
/// host as long to open its session). Past it, Connect asks Claude again.
pub const OPENING: std::time::Duration = std::time::Duration::from_secs(120);

/// The sign-ins Claude was asked to open and has not answered yet: the task whose node was asked,
/// the server, the revision that asked and when. A Connect while one is being opened waits for it
/// instead of asking Claude again, and the node's host stays open meanwhile, as it does while its
/// Claude listens for the browser's return.
#[derive(Default)]
pub struct Openings(Mutex<BTreeMap<(alondra_domain_model::TaskId, String), (u64, alondra_foundation::clock::Instant)>>);

impl Openings {
    pub fn begin(&self, task: &alondra_domain_model::TaskId, server: &str, since: u64) {
        self.0.lock_or_recover("the MCP sign-ins being opened").insert((task.clone(), server.into()), (since, alondra_foundation::clock::instant()));
    }

    pub fn end(&self, task: &alondra_domain_model::TaskId, server: &str) {
        self.0.lock_or_recover("the MCP sign-ins being opened").remove(&(task.clone(), server.into()));
    }

    /// The sign-in to `server` one of `tasks`' nodes is still opening, and the revision that asked.
    pub fn pending(&self, tasks: &[alondra_domain_model::TaskId], server: &str) -> Option<(alondra_domain_model::TaskId, u64)> {
        let mut openings = self.0.lock_or_recover("the MCP sign-ins being opened");
        let now = alondra_foundation::clock::instant();
        openings.retain(|_, (_, at)| now.saturating_duration_since(*at) < OPENING);
        tasks.iter().find_map(|task| openings.get(&(task.clone(), server.into())).map(|(since, _)| (task.clone(), *since)))
    }

    /// Whether `task`'s node was asked to open a sign-in that no Connect has seen answered yet.
    pub fn opening(&self, task: &alondra_domain_model::TaskId) -> bool {
        let now = alondra_foundation::clock::instant();
        self.0.lock_or_recover("the MCP sign-ins being opened").iter()
            .any(|((asked, _), (_, at))| asked == task && now.saturating_duration_since(*at) < OPENING)
    }
}

crate::extension!(Openings);

/// The sign-ins being opened on `runtime`'s nodes.
pub fn openings(runtime: &dyn crate::Runtime) -> &Openings {
    crate::extension(runtime)
}

/// What Connect, Reconnect and Sign out act on: the card the tasks that wait for a server wait
/// on, or a server the MCP servers screen names by its target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Card(InteractionId),
    Server(String),
}

impl Target {
    /// A server key names a server; anything else names a card, which must be one of Alondra's
    /// MCP waits for anything to act on it.
    pub fn of(id: &str) -> Option<Self> {
        Some(if id.starts_with(MCP_SERVER_PREFIX) { Self::Server(id.to_owned()) } else { Self::Card(InteractionId::from(id)) })
    }
}

/// Why a server is not deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing reports it any more, or its project is no longer listed.
    Gone,
    /// It is configured where the user deletes it, not in their own settings.
    Kept(McpOrigin),
    /// Claude could not delete it.
    Failed(String),
}

impl Refused {
    pub fn message(&self, name: &str, lang: alondra_view_model::Lang) -> String {
        let es = lang == alondra_view_model::Lang::Es;
        match self {
            Self::Gone if es => "Este servidor MCP ya no aparece".into(),
            Self::Gone => "This MCP server is no longer listed".into(),
            Self::Kept(McpOrigin::ProjectSettings) if es => format!("{name} está en la configuración compartida del proyecto, en su repositorio: bórralo allí"),
            Self::Kept(McpOrigin::ProjectSettings) => format!("{name} is in the project's shared settings, in its repository: delete it there"),
            Self::Kept(McpOrigin::Plugin) if es => format!("{name} lo aporta un plugin: desinstala el plugin para quitarlo"),
            Self::Kept(McpOrigin::Plugin) => format!("{name} comes from a plugin: uninstall the plugin to remove it"),
            Self::Kept(McpOrigin::Connector) if es => format!("{name} es un conector de tu cuenta: quítalo en la web del proveedor"),
            Self::Kept(McpOrigin::Connector) => format!("{name} is a connector of your account: remove it on the provider's website"),
            Self::Kept(McpOrigin::Managed) if es => format!("{name} lo configura tu organización"),
            Self::Kept(McpOrigin::Managed) => format!("{name} is configured by your organization"),
            Self::Kept(_) if es => format!("Alondra no sabe dónde está configurado {name}"),
            Self::Kept(_) => format!("Alondra does not know where {name} is configured"),
            Self::Failed(why) if es => format!("Claude Code no pudo borrar {name}: {why}"),
            Self::Failed(why) => format!("Claude Code could not delete {name}: {why}"),
        }
    }
}

/// The MCP servers as the agent the nodes run configures them, which its provider gives the
/// registry: what each server it lists is, and how one in the user's own settings is deleted.
pub trait McpServers: Send + Sync {
    /// The traits of a server the agent lists with `source`, its transport and `status`.
    fn traits(&self, source: Option<&str>, transport: Option<&str>, status: &str) -> alondra_foundation::McpTraits;
    /// The agent's arguments that delete the server `name`; `None` for a server Alondra does not
    /// delete.
    fn remove_arguments(&self, name: &str, traits: alondra_foundation::McpTraits) -> Option<Vec<String>>;
    /// Whether the agent's settings, under its profile or `home`, still have the server `name`
    /// where `traits` say it was for `project`. `None` when they cannot be read or Alondra does not
    /// delete it.
    fn still_configured(&self, profile: Option<&std::path::Path>, home: &std::path::Path, name: &str, traits: alondra_foundation::McpTraits, project: &std::path::Path)
        -> Option<bool>;
    /// The page of the provider's website where the user connects a connector of their account
    /// (`McpConnect::Connector`) without any node; `None` for a provider without connectors.
    fn connectors_page(&self) -> Option<&'static str> {
        None
    }
}

/// The registry's MCP servers, which the provider of the agent the nodes run gives; `None` without one.
pub fn servers_of(registry: &crate::Registry) -> Option<std::sync::Arc<dyn McpServers>> {
    registry.port::<dyn McpServers>()
}

#[cfg(test)]
mod openings_tests {
    use super::*;
    use alondra_domain_model::TaskId;

    // spec: mcp-sign-in/woken-host/opening-host-stays-open [unit]
    #[test]
    fn a_sign_in_being_opened_holds_its_node_until_connect_sees_it_answered() {
        let openings = Openings::default();
        let (task, other) = (TaskId::from("t-1"), TaskId::from("t-2"));
        openings.begin(&task, "linear", 7);
        assert!(openings.opening(&task), "its node is opening a sign-in");
        assert!(!openings.opening(&other), "another node is not");
        assert_eq!(openings.pending(&[other.clone(), task.clone()], "linear"), Some((task.clone(), 7)), "the next Connect waits for the same sign-in");
        assert_eq!(openings.pending(&[task.clone()], "notion"), None);
        openings.end(&task, "linear");
        assert!(!openings.opening(&task), "once Connect saw it answered, nothing holds the node for it");
    }
}
