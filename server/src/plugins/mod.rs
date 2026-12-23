//! The public plugins. The order here is the order on the page, and the order in which they add to the work items.
use crate::Plugin;

pub mod claude_tasks;
pub mod delta_threads;
pub mod github;
pub mod jenkins;
pub mod jira;
pub mod new_thread;
pub mod pr_commits;
pub mod pr_review;

pub fn all() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(delta_threads::DeltaThreads),
        Box::new(new_thread::NewThread),
        Box::new(github::Github::default()),
        Box::new(claude_tasks::ClaudeTasks),
        Box::new(jira::Jira),
        Box::new(jenkins::Jenkins::default()),
        Box::new(pr_commits::PrCommits),
        Box::new(pr_review::PrReview),
    ]
}
