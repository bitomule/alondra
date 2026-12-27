//! Where a pull request sits in a stack of pull requests built one on another.
use crate::{DomainState, PrState, PullRequest};

impl DomainState {
    /// The open pull request `pr` is built on: the one of its repository whose branch is its
    /// base, or, for a task stacked on another task's, that one while `pr` has not moved onto its base.
    pub fn stack_below(&self, pr: &PullRequest) -> Option<&PullRequest> {
        if pr.state != PrState::Open {
            return None;
        }
        let by_branch = self.pull_requests.values()
            .filter(|other| other.id != pr.id && other.state == PrState::Open && other.is_tracked() && other.same_repository_as(pr)
                && other.branch.as_deref() == Some(pr.base.as_str()))
            .min_by_key(|other| other.number);
        by_branch.or_else(|| {
            let declared = self.tasks.get(&pr.task_id)?.stack.as_ref()?;
            let upstream = self.pull_requests.get(self.surviving_pr(&declared.pr_id))?;
            (upstream.id != pr.id && upstream.state == PrState::Open && upstream.same_repository_as(pr) && pr.base != upstream.base).then_some(upstream)
        })
    }

    /// The pull requests built directly on `pr`, lowest number first.
    pub fn stack_above(&self, pr: &PullRequest) -> Vec<&PullRequest> {
        let mut above: Vec<&PullRequest> = self.pull_requests.values()
            .filter(|other| other.id != pr.id && self.stack_below(other).is_some_and(|below| below.id == pr.id))
            .collect();
        above.sort_by_key(|other| other.number);
        above
    }

    /// The pull requests of the stack `pr` belongs to, from the one at the bottom up, following
    /// the lowest-numbered one where it forks. A pull request on no stack is alone.
    pub fn stack_of<'a>(&'a self, pr: &'a PullRequest) -> Vec<&'a PullRequest> {
        let mut chain = vec![pr];
        while let Some(below) = self.stack_below(chain[0]).filter(|below| !chain.iter().any(|seen| seen.id == below.id)) {
            chain.insert(0, below);
        }
        while let Some(above) = self.stack_above(chain[chain.len() - 1]).into_iter().find(|above| !chain.iter().any(|seen| seen.id == above.id)) {
            chain.push(above);
        }
        chain
    }
}
