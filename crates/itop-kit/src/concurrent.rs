//! Requests sent at once (iTop Wrap addition). Swift awaited these one ticket class after
//! another; here they run alongside each other, as `TicketService::load` already did.

use std::future::Future;

use tokio::task::JoinSet;

use crate::error::ITopError;

/// Runs every task at once and returns the results in the order given, whatever order they
/// finish in. Callers read them in that order, so the error reported is the first one in that
/// order, as when they were awaited one after another (the later requests are sent anyway,
/// where the sequential code stopped at the first failure). A task that panics counts as
/// `UnexpectedResponse`, as in `TicketService::load`. Dropping the future cancels the tasks.
pub(crate) async fn in_order<T, F>(tasks: Vec<F>) -> Vec<Result<T, ITopError>>
where
    T: Send + 'static,
    F: Future<Output = Result<T, ITopError>> + Send + 'static,
{
    let count = tasks.len();
    let mut set = JoinSet::new();
    for (index, task) in tasks.into_iter().enumerate() {
        set.spawn(async move { (index, task.await) });
    }
    let mut results: Vec<Option<Result<T, ITopError>>> = (0..count).map(|_| None).collect();
    while let Some(joined) = set.join_next().await {
        if let Ok((index, result)) = joined {
            results[index] = Some(result);
        }
    }
    results
        .into_iter()
        .map(|r| r.unwrap_or(Err(ITopError::UnexpectedResponse)))
        .collect()
}
