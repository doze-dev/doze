//! A shared container: planned as any other, and looked at each time it became ready, before the connection that woke it
//! goes through: which data it has (`fresh.rs`).

use super::Shares;
use crate::container::ContainerPlanner;
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner, Structure};
use std::sync::Arc;

#[derive(Debug)]
pub struct SharedPlanner {
    container: Arc<ContainerPlanner>,
    shares: Shares,
}

impl SharedPlanner {
    #[must_use]
    pub fn new(container: Arc<ContainerPlanner>, shares: Shares) -> SharedPlanner {
        SharedPlanner { container, shares }
    }
}

impl Planner for SharedPlanner {
    fn plan<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        Box::pin(async move {
            let planned = self.container.plan(ctx).await?;
            // It is made and not started: that is for who runs the plan.
            if let Some(id) = self.container.id() {
                self.shares.starts(&self.container.want().block, id);
            }
            Ok(planned)
        })
    }

    fn endpoint(&self, ctx: &PlanCtx) -> Option<Endpoint> {
        self.container.endpoint(ctx)
    }

    fn blocked(&self) -> Option<String> {
        let why = self.container.blocked()?;
        Some(super::in_its_words(&self.container.want().block, &why))
    }

    fn before_serving(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.shares.became_ready(&self.container.want().block))
    }

    fn readiness(&self) -> Option<&dyn doze_engine::ready::Readiness> {
        self.container.readiness()
    }

    fn rest(&self) -> Option<&dyn doze_engine::rest::Rest> {
        self.container.rest()
    }

    fn structure(&self) -> Option<&dyn Structure> {
        self.container.structure()
    }
}
