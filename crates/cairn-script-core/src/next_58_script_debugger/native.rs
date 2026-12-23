//! Native scripts expose hook boundaries, not instruction-level debugging.

use super::{Debugger, Runtime, RuntimeError, Session, Site, Snapshot, Value};
use crate::script_host::{
    ScriptDispatchTable, ScriptHostContext, ScriptHostDelta, ScriptHostError,
};
use crate::scripting::{CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta};

impl Debugger {
    /// The debugger's script name is the exact registered module ID. Borrowing
    /// the table prevents a generation change between a pause and its resume.
    pub fn dispatch<'a>(
        &'a mut self,
        table: &'a mut ScriptDispatchTable,
        ctx: ScriptHostContext,
    ) -> Session<'a, ScriptHostDelta> {
        let starting = !table.has_started(&self.script, ctx.entity_id);
        self.session(HostUpdate {
            table,
            ctx,
            starting,
        })
    }

    /// Accepts a closure calling instance.call_update(ctx) without importing
    /// the editor or exposing a raw DLL handle. Drop before resume to cancel.
    pub fn tick<'a>(
        &'a mut self,
        ctx: ScriptTickContext,
        update: impl FnOnce(ScriptTickContext) -> ScriptTransformDelta + 'a,
    ) -> Session<'a, ScriptTransformDelta> {
        self.session(EditorTick {
            ctx,
            update: Some(update),
        })
    }
}

fn check_delta(fields: [(&'static str, [f32; 3]); 3]) -> Result<(), RuntimeError> {
    for (field, vector) in fields {
        if let Some(component) = vector.iter().position(|x| !x.is_finite()) {
            return Err(RuntimeError::NonFiniteDelta { field, component });
        }
    }
    Ok(())
}

struct HostUpdate<'a> {
    table: &'a mut ScriptDispatchTable,
    ctx: ScriptHostContext,
    starting: bool,
}

impl Runtime for HostUpdate<'_> {
    type Output = ScriptHostDelta;

    fn site(&self) -> Site {
        if self.starting {
            Site::OnStart
        } else {
            Site::OnUpdate
        }
    }

    fn snapshot(&self, debugger: &Debugger) -> Snapshot {
        let name = if self.starting {
            "on_start"
        } else {
            "on_update"
        };
        let mut view = debugger.snapshot([(self.site(), name, None)].into_iter());
        let ctx = &self.ctx;
        view.local("entity_id", Value::Unsigned(ctx.entity_id));
        view.local("frame_index", Value::Unsigned(ctx.frame_index));
        if let Some(stats) = self.table.stats(&debugger.script) {
            view.local("generation", Value::Unsigned(stats.generation));
        }
        view.local("delta_time", Value::Float(ctx.delta_time));
        view.local("elapsed_time", Value::Float(ctx.elapsed_time));
        view.local("position", Value::Vector(ctx.position));
        view.local("rotation_euler_deg", Value::Vector(ctx.rotation_euler_deg));
        view.local("scale", Value::Vector(ctx.scale));
        view.local("flags", Value::Unsigned(ctx.flags.into()));
        view
    }

    fn advance(&mut self, script: &str) -> Result<Option<Self::Output>, RuntimeError> {
        let host = self.table.host_abi();
        if !self.ctx.abi_version.is_compatible_with(host) {
            return Err(RuntimeError::Host(ScriptHostError::IncompatibleAbi {
                host,
                module: self.ctx.abi_version,
            }));
        }
        if self.starting {
            self.table
                .dispatch_start(script, &self.ctx)
                .map_err(RuntimeError::Host)?;
            self.starting = false;
            return Ok(None);
        }
        let delta = self
            .table
            .dispatch_update(script, &self.ctx)
            .map_err(RuntimeError::Host)?;
        check_delta([
            ("position_delta", delta.position_delta),
            ("rotation_delta_deg", delta.rotation_delta_deg),
            ("scale_factor", delta.scale_factor),
        ])?;
        Ok(Some(delta))
    }
}

struct EditorTick<F> {
    ctx: ScriptTickContext,
    update: Option<F>,
}

impl<F: FnOnce(ScriptTickContext) -> ScriptTransformDelta> Runtime for EditorTick<F> {
    type Output = ScriptTransformDelta;

    fn site(&self) -> Site {
        Site::OnUpdate
    }

    fn snapshot(&self, debugger: &Debugger) -> Snapshot {
        let mut view = debugger.snapshot([(self.site(), "cairn_on_update", None)].into_iter());
        let ctx = &self.ctx;
        view.local("entity_id", Value::Unsigned(ctx.entity_id));
        view.local("dt", Value::Float(ctx.dt));
        view.local("elapsed", Value::Float(ctx.elapsed));
        view.local("position", Value::Vector(ctx.position));
        view.local("rotation_deg", Value::Vector(ctx.rotation_deg));
        view.local("scale", Value::Vector(ctx.scale));
        view
    }

    fn advance(&mut self, _: &str) -> Result<Option<Self::Output>, RuntimeError> {
        if self.ctx.abi_version != CAIRN_SCRIPT_ABI_VERSION {
            return Err(RuntimeError::TickAbi {
                expected: CAIRN_SCRIPT_ABI_VERSION,
                actual: self.ctx.abi_version,
            });
        }
        let update = self.update.take().expect("tick consumed once");
        let delta = update(self.ctx);
        check_delta([
            ("position_offset", delta.position_offset),
            ("rotation_offset_deg", delta.rotation_offset_deg),
            ("scale_mul", delta.scale_mul),
        ])?;
        Ok(Some(delta))
    }
}
