//! Silent work is sampled outside the writer lane. Unknown CPU or process identity is never
//! evidence of a blocked command; a quiet background job is warned about, never terminated.
use crate::{gate::GateOf as _, hosts::HostsOf as _, live::LiveOf as _};
use alondra_core::clock;
use alondra_daemon_support::silent_work::{
    BlockReason, ConnectionWatch, Inactivity, MainThreadSample, SAMPLE_AFTER, main_thread_sample,
};
use alondra_domain_model::{AgentId, DomainState};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::admission::{open_task_of, waits_on_user};
use alondra_process_group::Member;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const PRIVACY_MESSAGE: &str = "Alondra detected a possible macOS privacy dialog: two process samples found the main thread blocked in a filesystem call, with no progress for five minutes. The blocked CLI was stopped. Continue your task using paths that do not require privacy permission; if access is necessary, ask the user through Alondra. Do not repeat the blocked traversal.";
const BACKGROUND_MESSAGE: &str = "Your background work has produced no observed output or progress and used less than two seconds of CPU for thirty minutes. Check whether it is waiting for input or a permission dialog, then continue your task. Alondra has left the work running and will send this warning only once for this job.";
const NETWORK_MESSAGE: &str = "The network connection to your provider API was lost and is reachable again. Check where your work stopped and continue your existing task. Alondra limits automatic network recovery to five continuations within six hours.";

#[derive(Default)]
struct Watched {
    identity: Option<Member>,
    privacy: Inactivity,
    samples: BTreeMap<Member, Inactivity>,
    jobs: BTreeMap<(String, i64), Inactivity>,
    network: ConnectionWatch,
    last_success: u64,
}

pub(crate) async fn run(domain: Arc<dyn Runtime>) {
    let origin = clock::instant();
    let mut watched: BTreeMap<AgentId, Watched> = BTreeMap::new();
    let web = alondra_engine_ports::web::client()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("network probe client");
    loop {
        clock::sleep(Duration::from_secs(30)).await;
        let native: BTreeMap<_, _> = domain.hosts().node_groups_by_agent().into_iter().collect();
        let state = domain.state();
        let candidates: Vec<_> = state
            .agents
            .keys()
            .filter(|agent| eligible(&state, agent) && domain.gate().paused(&agent.0).is_none())
            .cloned()
            .collect();
        watched.retain(|agent, watch| {
            let keep = open_task_of(&state, &agent.0).is_some();
            if !candidates.contains(agent) {
                watch.privacy.reset_measurement();
                watch.samples.clear();
                for tracker in watch.jobs.values_mut() {
                    tracker.reset_measurement();
                }
            }
            keep
        });
        drop(state);
        let table = domain.ports().processes().table();
        for agent in candidates {
            let Some(reported) = crate::reports(&*domain).session(&*domain, &agent.0) else {
                continue;
            };
            let host = native
                .get(&agent)
                .and_then(|pid| alondra_process_group::process(*pid).ok().flatten());
            let cli = native.get(&agent).and_then(|root| {
                table
                    .iter()
                    .find(|row| row.parent == *root)
                    .map(|row| row.pid)
            });
            let Some(cli) = cli
                .and_then(|pid| alondra_process_group::process(pid).ok().flatten())
                .filter(|cli| !cli.zombie)
            else {
                continue;
            };
            let watch = watched.entry(agent.clone()).or_default();
            if watch.identity != Some(cli) {
                watch.identity = Some(cli);
                watch.privacy.reset_measurement();
                watch.samples.clear();
            }
            if reported.successful_turns != watch.last_success {
                watch.last_success = reported.successful_turns;
                watch.network = ConnectionWatch::default();
            }
            let cpu = tree_cpu(&cli, &table);
            let now = clock::since(origin);
            let output = reported.last_event_at.unwrap_or_default();
            let quiet = watch.privacy.measure(now, cpu, output);
            if reported.tool.is_none()
                && reported.background.is_empty()
                && (quiet >= SAMPLE_AFTER || watch.network.disconnected())
            {
                let provider = Some(domain.state()).and_then(|state| {
                    open_task_of(&state, &agent.0)
                        .map(|task| state.task_account_key(&task).provider)
                });
                if let Some(provider) = provider.filter(|provider| {
                    domain
                        .live()
                        .api_watch
                        .network_available(*provider, alondra_core::now_millis())
                }) {
                    if let Some(reachable) =
                        crate::api_connectivity::reachable(&*domain, &web, provider).await
                    {
                        if !reachable {
                            domain
                                .live()
                                .api_watch
                                .network_failed(provider, alondra_core::now_millis());
                        }
                        if watch.network.observe(clock::since(origin), reachable) {
                            if let Some(reservation) = domain
                                .live()
                                .api_watch
                                .resume_network(provider, alondra_core::now_millis())
                            {
                                if notify(&*domain, &agent, NETWORK_MESSAGE) {
                                    watch.network.continued();
                                } else {
                                    domain.live().api_watch.refund_network(reservation);
                                }
                            }
                        }
                    }
                }
            }
            let processes = privacy_processes(&cli, &table);
            watch
                .samples
                .retain(|process, _| processes.contains(process));
            let mut recovered = false;
            for process in processes {
                let tracker = watch.samples.entry(process).or_default();
                let process_output = progress_stamp(&process, &cli, output);
                let quiet = tracker.measure(
                    clock::since(origin),
                    alondra_process_group::cpu_time(&process).ok().flatten(),
                    process_output,
                );
                let sample = if quiet >= SAMPLE_AFTER {
                    sample(&process).await
                } else {
                    None
                };
                if tracker.privacy_sample(quiet, sample) != Some(BlockReason::MacOsPrivacyDialog) {
                    continue;
                }
                let current_output = crate::reports(&*domain)
                    .session(&*domain, &agent.0)
                    .and_then(|latest| latest.last_event_at)
                    .map(|latest| progress_stamp(&process, &cli, latest));
                let still_quiet = current_output.is_some_and(|output| {
                    tracker.measure(
                        clock::since(origin),
                        alondra_process_group::cpu_time(&process).ok().flatten(),
                        output,
                    ) >= alondra_daemon_support::silent_work::PRIVACY_AFTER
                });
                if !still_quiet
                    || !alondra_process_group::alive(&cli).unwrap_or(false)
                    || !alondra_process_group::alive(&process).unwrap_or(false)
                    || !eligible(&domain.state(), &agent)
                    || domain.gate().paused(&agent.0).is_some()
                {
                    tracker.reset_measurement();
                    continue;
                }
                if let Some(task) = open_task_of(&domain.state(), &agent.0) {
                    if let Some(host) = host {
                        if domain.hosts().recover_blocked(
                            task,
                            agent.clone(),
                            host,
                            PRIVACY_MESSAGE,
                        ) {
                            log!("{} blocked: {:?}", agent.0, BlockReason::MacOsPrivacyDialog);
                            tracker.privacy_handled();
                            recovered = true;
                        }
                    }
                }
                break;
            }
            if recovered {
                continue;
            }
            let jobs: BTreeSet<_> = reported
                .background
                .iter()
                .map(|(id, job)| (id.clone(), job.started_at))
                .collect();
            watch.jobs.retain(|job, _| jobs.contains(job));
            for job in jobs {
                let measured = job_usage(&cli, &job.0, &table)
                    .or_else(|| (reported.background.len() == 1).then_some((cpu?, output)));
                let tracker = watch.jobs.entry(job.clone()).or_default();
                let quiet = match measured {
                    Some((cpu, output)) => tracker.measure(now, Some(cpu), output),
                    None => tracker.measure(now, None, output),
                };
                if tracker.background_warning(quiet) {
                    let message = format!("Background job {}: {BACKGROUND_MESSAGE}", job.0);
                    if notify(&*domain, &agent, &message) {
                        tracker.warned();
                    }
                }
            }
        }
    }
}

fn privacy_processes(cli: &Member, table: &[alondra_process_group::Entry]) -> Vec<Member> {
    privacy_members(
        cli,
        table,
        descendants(cli.pid, table)
            .into_iter()
            .filter(|pid| *pid != cli.pid)
            .filter_map(|pid| alondra_process_group::process(pid).ok().flatten())
            .collect(),
    )
}

fn progress_stamp(process: &Member, cli: &Member, session_output: i64) -> i64 {
    if process == cli {
        return session_output;
    }
    alondra_process_group::stdout_file(process)
        .ok()
        .flatten()
        .and_then(|(_, bytes)| i64::try_from(bytes).ok())
        .unwrap_or(session_output)
}

fn privacy_members(
    cli: &Member,
    table: &[alondra_process_group::Entry],
    tree: Vec<Member>,
) -> Vec<Member> {
    let group = table
        .iter()
        .find(|row| row.pid == cli.pid)
        .map(|row| row.group);
    let mut processes = vec![*cli];
    processes.extend(tree.into_iter().filter(|member| {
        !member.zombie
            && table
                .iter()
                .any(|row| row.pid == member.pid && Some(row.group) != group)
    }));
    processes
}

fn eligible(state: &DomainState, agent: &AgentId) -> bool {
    let Some(task) = open_task_of(state, &agent.0) else {
        return false;
    };
    matches!(
        state.live_state(&task),
        Some(alondra_domain::LiveState::Working(_))
    ) && state
        .lifecycle_of(&task)
        .is_ok_and(|lifecycle| lifecycle.cards().is_empty())
        && !state.task_facts(agent).awaits
        && !waits_on_user(state, &agent.0)
}

fn notify(domain: &dyn Runtime, agent: &AgentId, message: &str) -> bool {
    if !eligible(&domain.state(), agent) || domain.gate().paused(&agent.0).is_some() {
        return false;
    }
    let Some(task) = open_task_of(&domain.state(), &agent.0) else {
        return false;
    };
    let command = format!("silent-work-{}", alondra_foundation::random_hex(16));
    if let Err(error) = crate::domain_messages::tell_sdk_node(
        domain,
        &task,
        crate::node_push::ALONDRA,
        message,
        &command,
        false,
    ) {
        log!(
            "could not notify {task} about its silent work: {}",
            error.message
        );
        return false;
    }
    true
}

fn job_usage(
    root: &Member,
    job: &str,
    table: &[alondra_process_group::Entry],
) -> Option<(u64, i64)> {
    let members: Vec<_> = descendants(root.pid, table)
        .into_iter()
        .filter(|pid| *pid != root.pid)
        .filter_map(|pid| alondra_process_group::process(pid).ok().flatten())
        .collect();
    let rows: Vec<_> = members
        .iter()
        .map(|member| JobProcess {
            pid: member.pid,
            parent: table
                .iter()
                .find(|row| row.pid == member.pid)
                .map(|row| row.parent),
            output: alondra_process_group::stdout_file(member).ok().flatten(),
            cpu: alondra_process_group::cpu_time(member).ok().flatten(),
        })
        .collect();
    job_measurement(job, &rows)
}

struct JobProcess {
    pid: i32,
    parent: Option<i32>,
    output: Option<(std::path::PathBuf, u64)>,
    cpu: Option<u64>,
}

fn job_measurement(job: &str, rows: &[JobProcess]) -> Option<(u64, i64)> {
    let mut pids = BTreeSet::new();
    let filename = format!("{job}.output");
    let mut output = None;
    for row in rows {
        if let Some((path, bytes)) = &row.output
            && path.file_name() == Some(std::ffi::OsStr::new(&filename))
        {
            pids.insert(row.pid);
            output = Some(output.unwrap_or(0_u64).max(*bytes));
        }
    }
    let output = i64::try_from(output?).ok()?;
    loop {
        let children: Vec<_> = rows
            .iter()
            .filter(|row| {
                row.parent.is_some_and(|parent| pids.contains(&parent)) && !pids.contains(&row.pid)
            })
            .map(|row| row.pid)
            .collect();
        if children.is_empty() {
            break;
        }
        pids.extend(children);
    }
    let cpu = rows
        .iter()
        .filter(|row| pids.contains(&row.pid))
        .try_fold(0_u64, |total, row| total.checked_add(row.cpu?))?;
    Some((cpu, output))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_healthy_parent_does_not_hide_a_privacy_block_in_its_command_child() {
        let member = |pid| Member {
            pid,
            started: (1, 0),
            zombie: false,
        };
        let table = vec![
            alondra_process_group::Entry {
                pid: 1,
                parent: 0,
                group: 1,
                argv: vec![],
            },
            alondra_process_group::Entry {
                pid: 2,
                parent: 1,
                group: 1,
                argv: vec![],
            },
            alondra_process_group::Entry {
                pid: 3,
                parent: 1,
                group: 3,
                argv: vec![],
            },
            alondra_process_group::Entry {
                pid: 4,
                parent: 3,
                group: 3,
                argv: vec![],
            },
        ];
        assert_eq!(
            privacy_members(&member(1), &table, vec![member(2), member(3), member(4)]),
            vec![member(1), member(3), member(4)]
        );
        let mut watch = Watched::default();
        for now in [0, 300, 330] {
            let parent = watch.samples.entry(member(1)).or_default();
            let quiet = parent.measure(Duration::from_secs(now), Some(now * 1_000_000_000), 0);
            assert_eq!(
                parent.privacy_sample(
                    quiet,
                    Some(MainThreadSample {
                        total: 100,
                        filesystem: 0
                    })
                ),
                None
            );
            let child = watch.samples.entry(member(4)).or_default();
            let quiet = child.measure(Duration::from_secs(now), Some(0), 0);
            let child = child.privacy_sample(
                quiet,
                Some(MainThreadSample {
                    total: 100,
                    filesystem: 100,
                }),
            );
            assert_eq!(
                child,
                (now == 330).then_some(BlockReason::MacOsPrivacyDialog)
            );
        }
    }
    #[test]
    fn an_active_sibling_cannot_hide_a_silent_background_job() {
        let rows = |active_cpu, active_bytes| {
            vec![
                JobProcess {
                    pid: 10,
                    parent: Some(1),
                    output: Some(("/fixture/quiet.output".into(), 4)),
                    cpu: Some(10),
                },
                JobProcess {
                    pid: 11,
                    parent: Some(10),
                    output: None,
                    cpu: Some(20),
                },
                JobProcess {
                    pid: 12,
                    parent: Some(1),
                    output: Some(("/fixture/active.output".into(), active_bytes)),
                    cpu: Some(active_cpu),
                },
            ]
        };
        let mut quiet = Inactivity::default();
        let mut active = Inactivity::default();
        for seconds in [0, 900, 1800] {
            let rows = rows(seconds * 1_000_000_000, seconds);
            let (cpu, output) = job_measurement("quiet", &rows).unwrap();
            assert_eq!(
                (cpu, output),
                (30, 4),
                "the child counts once and the active sibling counts zero"
            );
            let silent = quiet.measure(Duration::from_secs(seconds), Some(cpu), output);
            let (cpu, output) = job_measurement("active", &rows).unwrap();
            let working = active.measure(Duration::from_secs(seconds), Some(cpu), output);
            assert!(!active.background_warning(working));
            assert_eq!(quiet.background_warning(silent), seconds == 1800);
        }
        quiet.warned();
        quiet.reset_measurement();
        assert!(
            !quiet.background_warning(Duration::from_secs(3600)),
            "user waits and resumption preserve the acknowledgement"
        );
        assert_eq!(job_measurement("missing", &rows(0, 0)), None);
    }
}

fn descendants(root: i32, table: &[alondra_process_group::Entry]) -> BTreeSet<i32> {
    let mut pids = BTreeSet::from([root]);
    loop {
        let children: Vec<_> = table
            .iter()
            .filter(|row| pids.contains(&row.parent) && !pids.contains(&row.pid))
            .map(|row| row.pid)
            .collect();
        if children.is_empty() {
            return pids;
        }
        pids.extend(children);
    }
}

fn tree_cpu(root: &Member, table: &[alondra_process_group::Entry]) -> Option<u64> {
    descendants(root.pid, table)
        .into_iter()
        .try_fold(0_u64, |total, pid| {
            let member = if pid == root.pid {
                *root
            } else {
                alondra_process_group::process(pid).ok()??
            };
            if member.zombie {
                return Some(total);
            }
            total.checked_add(alondra_process_group::cpu_time(&member).ok()??)
        })
}

async fn sample(process: &Member) -> Option<MainThreadSample> {
    if !alondra_process_group::alive(process).ok()? {
        return None;
    }
    let result = alondra_foundation::outside::AsyncCommand::new("/usr/bin/sample")
        .args([
            process.pid.to_string(),
            "1".into(),
            "10".into(),
            "-mayDie".into(),
            "-file".into(),
            "/dev/stdout".into(),
        ])
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .output();
    let output = clock::timeout(Duration::from_secs(5), result)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() || !alondra_process_group::alive(process).ok()? {
        return None;
    }
    main_thread_sample(std::str::from_utf8(&output.stdout).ok()?)
}
