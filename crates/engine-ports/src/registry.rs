//! One implementation of each port, by its type. A holder that panics leaves the map whole: one
//! insert or one lookup each, so a poisoned lock is recovered.
use crate::accounts::Accounts;
use crate::admission::{AdmissionEngine, AdmissionGate};
use crate::agent_host::AgentHost;
use crate::agent_workers::AgentProviders;
use crate::batch_hosts::BatchProviders;
use crate::disk::Disk;
use crate::domain_api::{AccountsApi, AdmissionApi, LiveApi, McpApi, MessagesApi, OrchestratorApi, PullRequestsApi, RuntimeApi, SdkApi, ToolsApi};
use crate::github::GitHub;
use crate::hosts::SdkHosts;
use crate::machine::MachineProbe;
use crate::mcp::McpServers;
use crate::node_reports::LiveReports;
use crate::orchestrator::OrchestratorEngine;
use crate::plugins::Plugins;
use crate::processes::Processes;
use crate::schedule_clock::ScheduleClock;
use crate::sdk::SdkEngine;
use crate::sign_in_returns::SignInReturns;
use crate::task_worktrees::TaskWorktrees;
use alondra_view_model::Screens;
use crate::worktrees::Worktrees;
use alondra_provider_contract::SessionWorktrees;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

#[derive(Default)]
pub struct Registry(RwLock<HashMap<TypeId, Box<dyn Any + Send + Sync>>>, crate::branch_refresh::Claims, crate::branch_refresh::FailedUpdates);

impl Registry {
    /// Makes `port` the implementation of `P`, in place of any before it.
    pub fn provide<P: ?Sized + Send + Sync + 'static>(&self, port: Arc<P>) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).insert(TypeId::of::<P>(), Box::new(port));
    }

    /// The implementation of `P` it was given, if any.
    pub fn port<P: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<P>> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).get(&TypeId::of::<P>())?.downcast_ref::<Arc<P>>().cloned()
    }

    /// The pull requests whose branch is being brought up to date: one caller at a time each.
    pub fn branch_update_claims(&self) -> &crate::branch_refresh::Claims {
        &self.1
    }

    /// The accepted pull requests that could not be brought up to date the last time.
    pub fn failed_updates(&self) -> &crate::branch_refresh::FailedUpdates {
        &self.2
    }

    /// The Mac's git and task worktrees.
    pub fn worktrees(&self) -> Arc<dyn Worktrees> {
        self.port::<dyn Worktrees>().expect("the root gives the registry the Mac's worktrees")
    }

    /// The worktrees each provider noted the sessions of a task's conversations made.
    pub fn session_worktrees(&self) -> Arc<dyn SessionWorktrees> {
        self.port::<dyn SessionWorktrees>().expect("the root gives the registry the providers' session worktrees")
    }

    pub fn clash_notices(&self) -> Option<Arc<dyn crate::clashes::ClashNotices>> {
        self.port::<dyn crate::clashes::ClashNotices>()
    }

    /// The spec files of task worktrees; absent where nothing reads them.
    pub fn edit_notices(&self) -> Option<Arc<dyn crate::edit_notices::EditNotices>> {
        self.port::<dyn crate::edit_notices::EditNotices>()
    }

    pub fn spec_worktrees(&self) -> Option<Arc<dyn crate::spec_worktrees::SpecWorktrees>> {
        self.port::<dyn crate::spec_worktrees::SpecWorktrees>()
    }

    /// Runs the suites a branch update expired; absent where nothing does.
    pub fn suite_runs(&self) -> Option<Arc<dyn crate::suite_runs::SuiteRuns>> {
        self.port::<dyn crate::suite_runs::SuiteRuns>()
    }

    pub fn branch_refresher(&self) -> Option<Arc<dyn crate::branch_refresh::BranchRefresher>> {
        self.port::<dyn crate::branch_refresh::BranchRefresher>()
    }

    /// The provider accounts as the Mac keeps them.
    pub fn accounts(&self) -> Arc<dyn Accounts> {
        self.port::<dyn Accounts>().expect("the root gives the registry the Mac's accounts")
    }

    /// Where Alondra's plugins are installed on the Mac.
    pub fn plugins(&self) -> Arc<dyn Plugins> {
        self.port::<dyn Plugins>().expect("the root gives the registry the Mac's plugins")
    }

    /// Claude's listeners for the returns of MCP sign-ins.
    pub fn sign_in_returns(&self) -> Arc<dyn SignInReturns> {
        self.port::<dyn SignInReturns>().expect("the root gives the registry the Mac's sign-in listeners")
    }

    /// The processes running on the Mac.
    pub fn processes(&self) -> Arc<dyn Processes> {
        self.port::<dyn Processes>().expect("the root gives the registry the Mac's processes")
    }

    /// The Mac's disks.
    pub fn disk(&self) -> Arc<dyn Disk> {
        self.port::<dyn Disk>().expect("the root gives the registry the Mac's disks")
    }

    /// GitHub, as the root or the test that opened the runtime gave it.
    pub fn github(&self) -> Arc<GitHub> {
        self.port::<GitHub>().expect("the root gives the registry GitHub")
    }

    /// The Mac's gauges.
    pub fn machine(&self) -> Arc<dyn MachineProbe> {
        self.port::<dyn MachineProbe>().expect("the root gives the registry the Mac's gauges")
    }

    /// The wall clock the schedule runner waits on.
    pub fn schedule_clock(&self) -> Arc<dyn ScheduleClock> {
        self.port::<dyn ScheduleClock>().expect("the root gives the registry the Mac's wall clock")
    }

    /// The ports nothing implements yet, by name.
    pub fn missing(&self) -> Vec<&'static str> {
        let mut missing: Vec<&'static str> = {
            let provided = self.0.read().unwrap_or_else(PoisonError::into_inner);
            every_port().into_iter().filter(|(port, _)| !provided.contains_key(port)).map(|(_, name)| name).collect()
        };
        if let Some(providers) = self.port::<AgentProviders>() {
            missing.extend(providers.missing().into_iter().map(|provider| match provider {
                alondra_core::accounts::Provider::Claude => "AgentProviders: Claude",
                alondra_core::accounts::Provider::Codex => "AgentProviders: Codex",
                alondra_core::accounts::Provider::Antigravity => "AgentProviders: Antigravity",
            }));
        }
        if let Some(providers) = self.port::<BatchProviders>() {
            missing.extend(providers.missing().into_iter().map(|provider| match provider {
                alondra_core::accounts::Provider::Claude => "BatchProviders: Claude",
                alondra_core::accounts::Provider::Codex => "BatchProviders: Codex",
                alondra_core::accounts::Provider::Antigravity => "BatchProviders: Antigravity",
            }));
        }
        missing
    }
}

fn every_port() -> [(TypeId, &'static str); 32] {
    [
        (TypeId::of::<dyn Accounts>(), "Accounts"),
        (TypeId::of::<dyn AccountsApi>(), "AccountsApi"),
        (TypeId::of::<AgentProviders>(), "AgentProviders"),
        (TypeId::of::<dyn AgentHost>(), "AgentHost"),
        (TypeId::of::<dyn AdmissionEngine>(), "AdmissionEngine"),
        (TypeId::of::<dyn AdmissionGate>(), "AdmissionGate"),
        (TypeId::of::<dyn AdmissionApi>(), "AdmissionApi"),
        (TypeId::of::<BatchProviders>(), "BatchProviders"),
        (TypeId::of::<dyn Disk>(), "Disk"),
        (TypeId::of::<GitHub>(), "GitHub"),
        (TypeId::of::<dyn LiveApi>(), "LiveApi"),
        (TypeId::of::<dyn LiveReports>(), "LiveReports"),
        (TypeId::of::<dyn MachineProbe>(), "MachineProbe"),
        (TypeId::of::<dyn McpApi>(), "McpApi"),
        (TypeId::of::<dyn McpServers>(), "McpServers"),
        (TypeId::of::<dyn MessagesApi>(), "MessagesApi"),
        (TypeId::of::<dyn OrchestratorEngine>(), "OrchestratorEngine"),
        (TypeId::of::<dyn OrchestratorApi>(), "OrchestratorApi"),
        (TypeId::of::<dyn Plugins>(), "Plugins"),
        (TypeId::of::<dyn Processes>(), "Processes"),
        (TypeId::of::<dyn PullRequestsApi>(), "PullRequestsApi"),
        (TypeId::of::<dyn RuntimeApi>(), "RuntimeApi"),
        (TypeId::of::<dyn ScheduleClock>(), "ScheduleClock"),
        (TypeId::of::<dyn SdkApi>(), "SdkApi"),
        (TypeId::of::<dyn SdkEngine>(), "SdkEngine"),
        (TypeId::of::<dyn SdkHosts>(), "SdkHosts"),
        (TypeId::of::<dyn Screens>(), "Screens"),
        (TypeId::of::<dyn SessionWorktrees>(), "SessionWorktrees"),
        (TypeId::of::<dyn SignInReturns>(), "SignInReturns"),
        (TypeId::of::<dyn TaskWorktrees>(), "TaskWorktrees"),
        (TypeId::of::<dyn ToolsApi>(), "ToolsApi"),
        (TypeId::of::<dyn Worktrees>(), "Worktrees"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Greets: Send + Sync {
        fn greet(&self) -> &'static str;
    }

    struct Hello;

    impl Greets for Hello {
        fn greet(&self) -> &'static str {
            "hello"
        }
    }

    #[test]
    fn a_registry_hands_out_the_port_it_was_given_and_none_it_was_not() {
        let registry = Registry::default();
        assert!(registry.port::<dyn Greets>().is_none());
        registry.provide::<dyn Greets>(Arc::new(Hello));
        assert_eq!(registry.port::<dyn Greets>().unwrap().greet(), "hello");
    }

    #[test]
    fn a_registry_names_every_port_nothing_implements() {
        let registry = Registry::default();
        assert_eq!(registry.missing(), ["Accounts", "AccountsApi", "AgentProviders", "AgentHost", "AdmissionEngine", "AdmissionGate", "AdmissionApi", "BatchProviders", "Disk", "GitHub", "LiveApi", "LiveReports", "MachineProbe", "McpApi", "McpServers", "MessagesApi", "OrchestratorEngine", "OrchestratorApi", "Plugins", "Processes", "PullRequestsApi", "RuntimeApi", "ScheduleClock", "SdkApi", "SdkEngine", "SdkHosts", "Screens", "SessionWorktrees", "SignInReturns", "TaskWorktrees", "ToolsApi", "Worktrees"]);
        struct Greeter;
        impl Greets for Greeter {
            fn greet(&self) -> &'static str {
                "hi"
            }
        }
        registry.provide::<dyn Greets>(Arc::new(Greeter));
        assert_eq!(registry.missing().len(), 32, "a port outside the required ones never counts");
    }
}
