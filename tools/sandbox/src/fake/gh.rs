// implements: github-reads
//! The `gh` calls Alondra makes, answered from `fakes/github/prs.json`. A PR's head is its branch's tip
//! in the sandbox's bare remote, so a push changes it as it does on GitHub.
use std::collections::BTreeMap;
use std::hash::Hasher as _;
use std::io::Write as _;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Fakes, git, write_json};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Checks {
    #[default]
    Success,
    Failure,
    Pending,
    None,
    /// Five checks the way a real CI leaves them: three passed, one failed after a re-run, one running.
    Mixed,
    /// Three checks: two passed, one still running.
    Running,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pr {
    pub number: u64,
    pub repository: String,
    pub branch: String,
    pub base: String,
    /// OPEN, CLOSED or MERGED.
    pub state: String,
    pub draft: bool,
    pub checks: Checks,
    /// The branch conflicts with its base.
    #[serde(default)]
    pub conflicts: bool,
    /// Its base requires an approving review it has not got.
    #[serde(default)]
    pub review_required: bool,
    /// GitHub lets the signed-in administrator merge it past that review.
    #[serde(default)]
    pub admin_may_merge: bool,
    /// Why `gh pr merge` fails, when it should.
    #[serde(default)]
    pub merge_error: Option<String>,
    /// The method and head of the merge that merged it.
    #[serde(default)]
    pub merged: Option<(String, String)>,
    /// Its description, as a test writes it.
    #[serde(default)]
    pub body: Option<String>,
}

pub const REPOSITORY: &str = "sandbox/repo";

type Prs = BTreeMap<u64, Pr>;
/// The checks each base branch requires, by branch.
type Required = BTreeMap<String, Vec<String>>;

/// The one ruleset the sandbox repository has: nobody may bypass what it requires.
const RULESET: u64 = 1;

impl Fakes {
    fn prs_path(&self) -> std::path::PathBuf {
        self.dir.join("github/prs.json")
    }

    pub fn prs(&self) -> Result<Prs> {
        match std::fs::read(self.prs_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Prs::new()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn pr(&self, number: u64) -> Result<Option<Pr>> {
        Ok(self.prs()?.remove(&number))
    }

    /// Changes PR `number` under the lock every `gh` call takes.
    pub fn update_pr(&self, number: u64, change: impl FnOnce(&mut Option<Pr>)) -> Result<()> {
        let _lock = self.lock("gh")?;
        let mut prs = self.prs()?;
        let mut pr = prs.remove(&number);
        change(&mut pr);
        if let Some(pr) = pr {
            prs.insert(number, pr);
        }
        write_json(&self.prs_path(), &prs)
    }

    fn required_path(&self) -> std::path::PathBuf {
        self.dir.join("github/required_checks.json")
    }

    fn required(&self) -> Result<Required> {
        match std::fs::read(self.required_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Required::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// Makes `branch` require `checks` to pass before a merge, or none of them when empty. Alondra
    /// reads the rules of a branch again only once something changed in the repository.
    pub fn require_checks(&self, branch: &str, checks: &[&str]) -> Result<()> {
        let _lock = self.lock("gh")?;
        let mut required = self.required()?;
        required.insert(branch.into(), checks.iter().map(|check| check.to_string()).collect());
        std::fs::create_dir_all(self.dir.join("github"))?;
        write_json(&self.required_path(), &required)
    }

    /// The checks the base of `pr` requires that have not passed at its head.
    fn unmet_checks(&self, pr: &Pr) -> Result<Vec<String>> {
        let mut required = self.required()?.remove(&pr.base).unwrap_or_default();
        let rollup = rollup(pr.checks);
        required.retain(|name| {
            let latest = rollup.as_array().into_iter().flatten().filter(|check| check["name"] == name.as_str()).next_back();
            latest.is_none_or(|check| check["conclusion"] != "SUCCESS")
        });
        Ok(required)
    }

    /// The commit the remote branch of `pr` points at.
    pub fn head(&self, pr: &Pr) -> Result<String> {
        git(&self.remote(), &["rev-parse", &format!("refs/heads/{}", pr.branch)])
    }
}

/// Runs one `gh` command: what to print, or the error and exit status `gh` would give.
pub fn run(fakes: &Fakes, args: &[String]) -> Result<i32> {
    fakes.record("gh", args)?;
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["api", "--include", "graphql", "--hostname", _, "-f", query, "-f", owner, "-f", name] = words.as_slice() {
        return read_together(fakes, query, owner, name);
    }
    if let ["api", "--include", "--method", method, "-H", _, path, rest @ ..] = words.as_slice() {
        return super::github_api::api(fakes, method, path, rest == ["--input", "-"]);
    }
    if let ["api", "graphql", "--hostname", _, "-f", query, "-f", _, "-f", _, "-F", number] = words.as_slice()
        && query.ends_with("{body}}}")
    {
        let number = number.trim_start_matches("number=").parse().unwrap_or_default();
        let body = fakes.pr(number)?.map(|pr| pr.body.unwrap_or_default());
        println!("{}", json!({"data": {"repository": {"pullRequest": {"body": body}}}}));
        return Ok(0);
    }
    let answer = match words.as_slice() {
        ["auth", "token", "--hostname", host] => token(host),
        ["pr", "view", url, "--json", fields, rest @ ..] if url.starts_with("https://") => view(fakes, url, fields, rest),
        ["pr", "view", "--json", fields, ..] => view_branch(fakes, fields),
        ["pr", "merge", url, method, "--match-head-commit", head] => merge(fakes, url, method, head),
        ["pr", "merge", url, method, "--match-head-commit", head, "--admin"] => merge(fakes, url, method, head),
        ["pr", "diff", url] => diff(fakes, url),
        ["pr", "ready", url] => change(fakes, url, |pr| pr.draft = false),
        ["pr", "close", url, ..] => change(fakes, url, |pr| pr.state = "CLOSED".into()),
        ["auth", "token", "--hostname", _] => Ok("sandbox-token".into()),
        ["repo", "view", _, "--json", "defaultBranchRef"] => Ok(json!({"defaultBranchRef": {"name": "main"}}).to_string()),
        ["repo", "view", _, "--json", _] => Ok(json!({"mergeCommitAllowed": false, "squashMergeAllowed": true, "rebaseMergeAllowed": false}).to_string()),
        ["auth", "token", "--hostname", _] => Ok("sandbox".into()),
        ["api", "graphql", "--hostname", _, "-f", query, "-f", _, "-f", _, "-F", number] if query.contains("{body}") => description(fakes, number),
        ["api", "graphql", ..] => Ok("false".into()),
        ["api", "--include", "--hostname", _, request @ ..] => return rest(fakes, request),
        _ => Err(format!("the sandbox's gh does not know `gh {}`", args.join(" "))),
    };
    match answer {
        Ok(text) => {
            println!("{text}");
            Ok(0)
        }
        Err(error) => {
            eprintln!("{error}");
            Ok(1)
        }
    }
}

/// The description of a pull request, as a delivery reads it on its own.
fn description(fakes: &Fakes, number: &str) -> Result<String, String> {
    let pr = number.trim_start_matches("number=").parse().ok().and_then(|number| fakes.pr(number).ok().flatten());
    let pr = pr.ok_or_else(|| format!("GraphQL: Could not resolve to a PullRequest with the {number}."))?;
    Ok(json!({"data": {"repository": {"pullRequest": {"body": body(&pr)}}}}).to_string())
}

fn body(pr: &Pr) -> &str {
    pr.body.as_deref().unwrap_or("Made by a scripted sandbox node.")
}

/// What `gh auth token` prints: the daemon reads it before every GitHub call, and the fake `gh`
/// is signed in to github.com only, as a Mac with one account is.
fn token(host: &str) -> Result<String, String> {
    match host {
        "github.com" => Ok("sandbox-token".into()),
        _ => Err(format!("no oauth token found for {host}")),
    }
}

/// The batched GraphQL read of every pull request Alondra follows in a repository, with the
/// repository's merge settings. While `github/rate_limited_until` holds a time (Unix seconds),
/// GitHub refuses it for the account's spent budget, as it does with HTTP 200 and no points left.
fn read_together(fakes: &Fakes, query: &str, owner: &str, name: &str) -> Result<i32> {
    if let Some(reset) = std::fs::read_to_string(fakes.dir.join("github/rate_limited_until")).ok().and_then(|text| text.trim().parse::<u64>().ok())
        && reset > std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs()
    {
        print!("HTTP/2.0 200 OK\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: {reset}\r\n\r\n{}",
            json!({"errors": [{"type": "RATE_LIMIT", "message": "API rate limit already exceeded for user ID 1."}]}));
        return Ok(0);
    }
    let repository = format!("{}/{}", owner.trim_start_matches("owner="), name.trim_start_matches("name="));
    let mut answer = serde_json::Map::from_iter([
        ("mergeCommitAllowed".to_owned(), json!(false)), ("squashMergeAllowed".to_owned(), json!(true)), ("rebaseMergeAllowed".to_owned(), json!(false)),
        ("viewerPermission".to_owned(), json!("ADMIN")),
    ]);
    let mut errors = Vec::new();
    for alias in query.split(':').filter_map(|part| part.rsplit(['{', ' ']).next()).filter(|alias| alias.starts_with('p')) {
        let Ok(number) = alias[1..].parse::<u64>() else { continue };
        let pr = fakes.pr(number)?.filter(|pr| pr.repository == repository);
        let value = match &pr {
            Some(pr) => grouped(fakes, pr)?,
            None => {
                errors.push(json!({"type": "NOT_FOUND", "path": ["repository", alias], "message": format!("Could not resolve to a PullRequest with the number of {number}.")}));
                Value::Null
            }
        };
        answer.insert(alias.to_owned(), value);
    }
    let mut body = json!({"data": {"repository": answer}});
    if !errors.is_empty() {
        body["errors"] = Value::Array(errors);
    }
    print!("HTTP/2.0 200 OK\r\nX-Ratelimit-Remaining: 4999\r\n\r\n{body}");
    Ok(0)
}

/// A pull request as the grouped read gives it: the checks hang from its last commit, and a
/// commit no check reported on has none at all.
fn grouped(fakes: &Fakes, pr: &Pr) -> Result<Value> {
    let fields = "state,headRefOid,baseRefOid,baseRefName,headRefName,statusCheckRollup,isDraft,url,title,body,additions,deletions,changedFiles,mergeable,mergeStateStatus,reviewDecision,viewerCanMergeAsAdmin,fullDatabaseId,id";
    let mut value = facts(fakes, pr, fields).map_err(anyhow::Error::msg)?;
    let checks = value.as_object_mut().and_then(|pr| pr.remove("statusCheckRollup")).unwrap_or_default();
    let rollup = match checks.as_array() {
        Some(list) if !list.is_empty() => json!({"contexts": {"nodes": list}}),
        _ => Value::Null,
    };
    value["commits"] = json!({"nodes": [{"commit": {"statusCheckRollup": rollup}}]});
    Ok(value)
}

/// What GitHub answers one `gh api --include` GET: the status, the ETag when the path has one,
/// and the body.
struct Answer {
    status: u16,
    etag: Option<String>,
    body: Vec<u8>,
}

impl Answer {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self { status: 200, etag: None, body: body.into() }
    }

    fn json(value: Value) -> Self {
        Self::ok(value.to_string())
    }

    fn not_found() -> Self {
        Self { status: 404, etag: None, body: json!({"message": "Not Found"}).to_string().into_bytes() }
    }

    /// The same answer with the ETag of its body, or 304 to a request that carries it.
    fn conditional(mut self, known: Option<&str>) -> Self {
        let etag = format!("\"{:016x}\"", digest(&self.body));
        if known == Some(etag.as_str()) {
            self.status = 304;
            self.body.clear();
        }
        self.etag = Some(etag);
        self
    }

    /// Prints it as `gh api --include` does, and gives the status `gh` exits with.
    fn print(self) -> Result<i32> {
        let reason = match self.status {
            200 => "OK",
            304 => "Not Modified",
            _ => "Not Found",
        };
        let mut out = std::io::stdout().lock();
        write!(out, "HTTP/2.0 {} {reason}\r\n", self.status)?;
        if let Some(etag) = &self.etag {
            write!(out, "ETag: {etag}\r\n")?;
        }
        write!(out, "\r\n")?;
        out.write_all(&self.body)?;
        out.flush()?;
        if self.status == 200 {
            return Ok(0);
        }
        eprintln!("gh: {reason} (HTTP {})", self.status);
        Ok(1)
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// `gh api --include --hostname <host> [-H <header>]... <endpoint>`.
fn rest(fakes: &Fakes, request: &[&str]) -> Result<i32> {
    let Some((endpoint, mut options)) = request.split_last().map(|(endpoint, options)| (*endpoint, options)) else {
        bail!("gh api names no endpoint");
    };
    let (mut accept, mut known) = ("", None);
    while let ["-H", header, after @ ..] = options {
        match header.split_once(": ") {
            Some(("Accept", value)) => accept = value,
            Some(("If-None-Match", value)) => known = Some(value),
            _ => bail!("the sandbox's gh does not know the header {header:?}"),
        }
        options = after;
    }
    get(fakes, endpoint, accept, known)?.print()
}

/// The REST reads Alondra makes of the sandbox repository: what changed in it, the rules of its
/// branches, and what brings a description's images.
fn get(fakes: &Fakes, endpoint: &str, accept: &str, known: Option<&str>) -> Result<Answer> {
    let (path, query) = endpoint.split_once('?').unwrap_or((endpoint, ""));
    let Some(rest) = path.strip_prefix(&format!("repos/{REPOSITORY}")) else { return Ok(Answer::not_found()) };
    let parts: Vec<&str> = rest.split('/').skip(1).collect();
    Ok(match parts.as_slice() {
        [] => Answer::json(json!({"full_name": REPOSITORY})),
        ["pulls"] if query.split('&').any(|param| param == "state=open") => Answer::json(open_listing(fakes)?).conditional(known),
        ["pulls", number] => match fakes.pr(number.parse().unwrap_or_default())? {
            Some(_) => Answer::json(json!({"body_html": ""})),
            None => Answer::not_found(),
        },
        ["commits", head, "check-runs"] => {
            let runs = fakes.prs()?.values().find(|pr| fakes.head(pr).is_ok_and(|at| at == *head)).map_or_else(|| json!([]), |pr| rollup(pr.checks));
            Answer::json(json!({"total_count": runs.as_array().map_or(0, Vec::len), "check_runs": runs})).conditional(known)
        }
        ["git", "ref", "heads", branch @ ..] => match git(&fakes.remote(), &["rev-parse", "--verify", &format!("refs/heads/{}", branch.join("/"))]) {
            Ok(sha) => Answer::json(json!({"object": {"sha": sha}})).conditional(known),
            Err(_) => Answer::not_found(),
        },
        ["rules", "branches", branch @ ..] => {
            let checks = fakes.required()?.remove(&decoded(&branch.join("/"))).unwrap_or_default();
            let checks: Vec<Value> = checks.iter().map(|check| json!({"context": check})).collect();
            Answer::json(match checks.is_empty() {
                true => json!([]),
                false => json!([{"type": "required_status_checks", "ruleset_id": RULESET, "parameters": {"required_status_checks": checks}}]),
            })
        }
        ["rulesets", id] if *id == RULESET.to_string() => Answer::json(json!({"id": RULESET, "name": "Required checks", "current_user_can_bypass": "never"})),
        ["contents", file @ ..] => contents(fakes, &file.join("/"), query, accept)?,
        _ => Answer::not_found(),
    })
}

/// The most recently updated open pull request, alone, as `per_page=1` asks for it. Any change to
/// an open one changes it. As on GitHub, a check that ends changes nothing here, and a push to
/// any branch moves only the date of the repository it embeds.
fn open_listing(fakes: &Fakes) -> Result<Value> {
    let mut seen = String::new();
    let mut latest = None;
    for pr in fakes.prs()?.into_values().filter(|pr| pr.state == "OPEN") {
        let head = fakes.head(&pr).unwrap_or_default();
        seen.push_str(&serde_json::to_string(&Pr { checks: Checks::None, ..pr.clone() })?);
        seen.push_str(&head);
        latest = Some((pr, head));
    }
    let Some((pr, head)) = latest else { return Ok(json!([])) };
    let pushed = git(&fakes.remote(), &["for-each-ref", "--format=%(objectname)", "refs/heads"])?;
    Ok(json!([{
        "number": pr.number, "state": "open", "updated_at": format!("{:016x}", digest(seen.as_bytes())),
        "head": {"ref": pr.branch, "sha": head},
        "base": {"ref": pr.base, "repo": {"full_name": pr.repository, "pushed_at": format!("{:016x}", digest(pushed.as_bytes()))}},
    }]))
}

fn contents(fakes: &Fakes, file: &str, query: &str, accept: &str) -> Result<Answer> {
    let reference = query.strip_prefix("ref=").unwrap_or("HEAD");
    let object = format!("{}:{}", decoded(reference), decoded(file));
    let Ok(size) = git(&fakes.remote(), &["cat-file", "-s", &object]) else { return Ok(Answer::not_found()) };
    if git(&fakes.remote(), &["cat-file", "-t", &object]).ok().as_deref() != Some("blob") {
        return Ok(Answer::json(json!([])));
    }
    if accept.contains("raw") {
        let out = std::process::Command::new("git").arg("-C").arg(fakes.remote()).args(["cat-file", "blob", &object]).output()?;
        return Ok(Answer::ok(out.stdout));
    }
    Ok(Answer::json(json!({"type": "file", "size": size.parse::<u64>().unwrap_or_default(), "path": decoded(file)})))
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn number_of(url: &str) -> Result<u64, String> {
    url.rsplit_once("/pull/")
        .and_then(|(_, number)| number.trim_end_matches('/').parse().ok())
        .ok_or_else(|| format!("not a pull request URL: {url}"))
}

fn found(fakes: &Fakes, url: &str) -> Result<Pr, String> {
    let number = number_of(url)?;
    fakes.pr(number).map_err(|error| error.to_string())?.ok_or_else(|| format!("GraphQL: Could not resolve to a PullRequest with the number of {number}."))
}

/// The checks GitHub reports on a head in the state `checks`.
fn rollup(checks: Checks) -> Value {
    let mut runs = match checks {
        Checks::None => json!([]),
        Checks::Success => json!([{"name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"}]),
        Checks::Failure => json!([{"name": "build", "status": "COMPLETED", "conclusion": "FAILURE"}]),
        Checks::Pending => json!([{"name": "build", "status": "IN_PROGRESS", "conclusion": ""}]),
        Checks::Mixed => json!([
            {"name": "build", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "unit tests", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "ui tests", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "ui tests", "status": "COMPLETED", "conclusion": "FAILURE", "startedAt": "2026-10-27T10:20:00Z"},
            {"name": "preview deploy", "status": "IN_PROGRESS", "conclusion": "", "startedAt": "2026-10-27T10:21:00Z"},
        ]),
        Checks::Running => json!([
            {"name": "build", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-10-27T10:00:00Z"},
            {"name": "unit tests", "status": "IN_PROGRESS", "conclusion": "", "startedAt": "2026-10-27T10:01:00Z"},
        ]),
    };
    for run in runs.as_array_mut().into_iter().flatten() {
        run["__typename"] = json!("CheckRun");
    }
    runs
}

fn facts(fakes: &Fakes, pr: &Pr, fields: &str) -> Result<Value, String> {
    let head = fakes.head(pr).map_err(|error| error.to_string())?;
    let rollup = rollup(pr.checks);
    let remote = fakes.remote();
    let title = git(&remote, &["log", "-1", "--format=%s", &head]).unwrap_or_default();
    let (mut additions, mut deletions, mut files) = (0u64, 0u64, 0u64);
    for line in git(&remote, &["diff", "--numstat", &format!("{}...{head}", pr.base)]).unwrap_or_default().lines() {
        let mut columns = line.split_whitespace();
        additions += columns.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        deletions += columns.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        files += 1;
    }
    let held = !fakes.unmet_checks(pr).map_err(|error| error.to_string())?.is_empty();
    let (mergeable, merge_state) = match (pr.state.as_str(), pr.checks) {
        ("OPEN", _) if pr.conflicts => ("CONFLICTING", "DIRTY"),
        ("OPEN", _) if held => ("MERGEABLE", "BLOCKED"),
        ("OPEN", Checks::Failure | Checks::Mixed) => ("MERGEABLE", "UNSTABLE"),
        ("OPEN", Checks::Pending | Checks::Running) => ("MERGEABLE", "BLOCKED"),
        ("OPEN", _) if pr.draft => ("MERGEABLE", "DRAFT"),
        ("OPEN", _) if pr.review_required => ("MERGEABLE", "BLOCKED"),
        ("OPEN", _) => ("MERGEABLE", "CLEAN"),
        _ => ("UNKNOWN", "UNKNOWN"),
    };
    let base_head = git(&remote, &["rev-parse", &pr.base]).unwrap_or_default();
    let all = json!({
        "state": pr.state, "headRefOid": head, "baseRefOid": base_head.trim(), "baseRefName": pr.base, "headRefName": pr.branch, "statusCheckRollup": rollup,
        "isDraft": pr.draft, "url": format!("https://github.com/{}/pull/{}", pr.repository, pr.number),
        "title": title, "body": body(pr), "additions": additions, "deletions": deletions,
        "changedFiles": files, "mergeable": mergeable, "mergeStateStatus": merge_state,
        "reviewDecision": if pr.review_required { "REVIEW_REQUIRED" } else { "" }, "viewerCanMergeAsAdmin": pr.admin_may_merge, "fullDatabaseId":(1_000_000 + pr.number).to_string(), "id": format!("PR_sandbox_{}", pr.number),
    });
    let mut picked = serde_json::Map::new();
    for field in fields.split(',') {
        picked.insert(field.into(), all.get(field).cloned().ok_or_else(|| format!("Unknown JSON field: {field:?}"))?);
    }
    Ok(Value::Object(picked))
}

/// `gh pr diff`: the PR's unified diff against its base, as GitHub gives it.
fn diff(fakes: &Fakes, url: &str) -> Result<String, String> {
    let pr = found(fakes, url)?;
    let head = fakes.head(&pr).map_err(|error| error.to_string())?;
    git(&fakes.remote(), &["diff", &format!("{}...{head}", pr.base)]).map_err(|error| error.to_string())
}

fn view(fakes: &Fakes, url: &str, fields: &str, rest: &[&str]) -> Result<String, String> {
    let pr = found(fakes, url)?;
    let value = facts(fakes, &pr, fields)?;
    match rest {
        ["--jq", query] => {
            let field = query.trim_start_matches('.');
            Ok(value.get(field).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned)).unwrap_or_default())
        }
        [] => Ok(value.to_string()),
        _ => Err(format!("the sandbox's gh does not know {rest:?}")),
    }
}

/// `gh pr view` inside a worktree: the PR of the branch checked out there.
fn view_branch(fakes: &Fakes, fields: &str) -> Result<String, String> {
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let branch = git(&here, &["rev-parse", "--abbrev-ref", "HEAD"]).map_err(|error| error.to_string())?;
    let prs = fakes.prs().map_err(|error| error.to_string())?;
    let pr = prs.values().find(|pr| pr.branch == branch).ok_or_else(|| format!("no pull requests found for branch \"{branch}\""))?;
    Ok(facts(fakes, pr, fields)?.to_string())
}

fn merge(fakes: &Fakes, url: &str, method: &str, head: &str) -> Result<String, String> {
    let number = number_of(url)?;
    let mut outcome = Err(String::new());
    fakes
        .update_pr(number, |slot| {
            outcome = (|| {
                let pr = slot.as_mut().ok_or_else(|| format!("no pull request {number}"))?;
                if let Some(error) = &pr.merge_error {
                    return Err(error.clone());
                }
                if pr.state != "OPEN" {
                    return Err(format!("Pull request {} is not mergeable: it is {}", pr.number, pr.state.to_lowercase()));
                }
                let current = fakes.head(pr).map_err(|error| error.to_string())?;
                if current != head {
                    return Err(format!("Head branch was modified. Review and try the merge again. ({current} is not {head})"));
                }
                if let Some(check) = fakes.unmet_checks(pr).map_err(|error| error.to_string())?.first() {
                    return Err(format!("GraphQL: Required status check \"{check}\" has not passed. (mergePullRequest)"));
                }
                pr.state = "MERGED".into();
                pr.merged = Some((method.trim_start_matches("--").into(), head.into()));
                Ok(format!("✓ Squashed and merged pull request {}", pr.number))
            })();
        })
        .map_err(|error| error.to_string())?;
    outcome
}

fn change(fakes: &Fakes, url: &str, apply: impl FnOnce(&mut Pr)) -> Result<String, String> {
    let number = number_of(url)?;
    let mut missing = false;
    fakes
        .update_pr(number, |slot| match slot {
            Some(pr) => apply(pr),
            None => missing = true,
        })
        .map_err(|error| error.to_string())?;
    if missing {
        return Err(format!("no pull request {number}"));
    }
    Ok(String::new())
}

/// Opens PR `number` for the branch checked out in `worktree`.
pub fn open(fakes: &Fakes, worktree: &std::path::Path, number: u64, draft: bool, checks: Checks) -> Result<Pr> {
    let branch = git(worktree, &["rev-parse", "--abbrev-ref", "HEAD"]).context("the worktree's branch")?;
    if branch == "HEAD" {
        bail!("{} has no branch checked out", worktree.display());
    }
    let pr = Pr {
        number,
        repository: REPOSITORY.into(),
        branch,
        base: "main".into(),
        state: "OPEN".into(),
        draft,
        checks,
        conflicts: false,
        review_required: false,
        admin_may_merge: false,
        merge_error: None,
        merged: None,
        body: None,
    };
    let stored = pr.clone();
    fakes.update_pr(number, move |slot| *slot = Some(stored))?;
    Ok(pr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gh(fakes: &Fakes, words: &[&str]) -> i32 {
        run(fakes, &words.iter().map(|word| word.to_string()).collect::<Vec<_>>()).unwrap()
    }

    /// A sandbox whose PR 1 merges branch `work` into `main`, with `build` in the state `checks`.
    fn opened(checks: Checks) -> (tempfile::TempDir, Fakes) {
        let sandbox = tempfile::tempdir().unwrap();
        std::fs::create_dir(sandbox.path().join("fakes")).unwrap();
        let fakes = Fakes::open(sandbox.path()).unwrap();
        let work = sandbox.path().join("repo");
        std::fs::create_dir(&work).unwrap();
        let commit = ["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--allow-empty", "-m", "Work"];
        git(&work, &["init", "-q", "-b", "main"]).unwrap();
        git(&work, &commit).unwrap();
        git(&work, &["checkout", "-q", "-b", "work"]).unwrap();
        git(&work, &commit).unwrap();
        git(sandbox.path(), &["clone", "-q", "--bare", "repo", "remote.git"]).unwrap();
        open(&fakes, &work, 1, false, checks).unwrap();
        (sandbox, fakes)
    }

    #[test]
    fn the_grouped_read_hangs_the_checks_from_the_last_commit() {
        let (_sandbox, fakes) = opened(Checks::Failure);
        let pr = grouped(&fakes, &fakes.pr(1).unwrap().unwrap()).unwrap();
        let run = &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][0];
        assert_eq!((run["name"].as_str(), run["conclusion"].as_str()), (Some("build"), Some("FAILURE")), "{pr}");
        assert!(pr.get("statusCheckRollup").is_none(), "{pr}");
    }

    #[test]
    fn the_open_listing_is_not_modified_until_a_pull_request_changes() {
        let (_sandbox, fakes) = opened(Checks::Success);
        let endpoint = format!("repos/{REPOSITORY}/pulls?state=open&sort=updated&direction=desc&per_page=1");
        let first = get(&fakes, &endpoint, "", None).unwrap();
        assert_eq!(first.status, 200);
        assert_eq!(get(&fakes, &endpoint, "", first.etag.as_deref()).unwrap().status, 304);
        fakes.update_pr(1, |pr| pr.as_mut().unwrap().body = Some("Changed".into())).unwrap();
        assert_eq!(get(&fakes, &endpoint, "", first.etag.as_deref()).unwrap().status, 200);
    }

    #[test]
    fn a_red_required_check_blocks_the_merge() {
        let (_sandbox, fakes) = opened(Checks::Failure);
        fakes.require_checks("main", &["build"]).unwrap();
        let rules = get(&fakes, &format!("repos/{REPOSITORY}/rules/branches/main?per_page=100"), "", None).unwrap();
        assert!(String::from_utf8_lossy(&rules.body).contains(r#""context":"build""#));
        let head = fakes.head(&fakes.pr(1).unwrap().unwrap()).unwrap();
        let url = format!("https://github.com/{REPOSITORY}/pull/1");
        let refused = merge(&fakes, &url, "--squash", &head).unwrap_err();
        assert!(refused.contains("build"), "{refused}");
        fakes.update_pr(1, |pr| pr.as_mut().unwrap().checks = Checks::Success).unwrap();
        merge(&fakes, &url, "--squash", &head).unwrap();
    }

    #[test]
    fn the_fake_gh_is_signed_in_to_github_com_and_to_no_other_host() {
        let sandbox = tempfile::tempdir().unwrap();
        std::fs::create_dir(sandbox.path().join("fakes")).unwrap();
        let fakes = Fakes::open(sandbox.path()).unwrap();
        assert_eq!(gh(&fakes, &["auth", "token", "--hostname", "github.com"]), 0);
        assert_eq!(gh(&fakes, &["auth", "token", "--hostname", "git.example.com"]), 1);
    }
}
