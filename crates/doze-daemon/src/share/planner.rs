//! A container of the shared stack: planned as any other, and every stack's part that is due is made in it each time it
//! became ready, before the connection that woke it goes through.

use super::Parts;
use crate::container::ContainerPlanner;
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner, Structure};
use std::sync::Arc;

#[derive(Debug)]
pub struct SharedPlanner {
    container: Arc<ContainerPlanner>,
    parts: Parts,
}

impl SharedPlanner {
    #[must_use]
    pub fn new(container: Arc<ContainerPlanner>, parts: Parts) -> SharedPlanner {
        SharedPlanner { container, parts }
    }
}

impl Planner for SharedPlanner {
    fn plan<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        self.container.plan(ctx)
    }

    fn endpoint(&self, ctx: &PlanCtx) -> Option<Endpoint> {
        self.container.endpoint(ctx)
    }

    fn blocked(&self) -> Option<String> {
        self.container.blocked()
    }

    fn before_serving(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.parts.serve(&self.container.want().block))
    }

    fn readiness(&self) -> Option<&dyn doze_engine::ready::Readiness> {
        self.container.readiness()
    }

    fn structure(&self) -> Option<&dyn Structure> {
        self.container.structure()
    }
}
