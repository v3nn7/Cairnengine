use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context, Result, bail, ensure};
use naga::{
    AddressSpace, ArraySize, Handle, ResourceBinding, ShaderStage, Type, TypeInner, UniqueArena,
};

/// SceneRenderer uses min_binding_size: None for uniforms. In that case wgpu
/// can defer a size error until the first draw. Check the host interface here.
pub(super) struct Interface {
    entries: BTreeSet<(ShaderStage, String)>,
    bindings: BTreeMap<ResourceBinding, (AddressSpace, Handle<Type>)>,
    types: UniqueArena<Type>,
}

impl Interface {
    pub(super) fn read(label: &str, source: &str) -> Result<Self> {
        crate::shader_check::validate_wgsl_source(source, label)?;
        // shader_check returns () rather than the IR. Reflect only on a cache miss.
        let module = naga::front::wgsl::parse_str(source)
            .with_context(|| format!("Could not reflect {label}"))?;
        ensure!(
            !module.entry_points.is_empty(),
            "{label} has no entry points"
        );
        let entries = module
            .entry_points
            .into_iter()
            .map(|entry| (entry.stage, entry.name))
            .collect();
        let mut bindings = BTreeMap::new();
        for (_, global) in module.global_variables.iter() {
            if let Some(binding) = global.binding {
                ensure!(
                    bindings
                        .insert(binding, (global.space, global.ty))
                        .is_none(),
                    "{label} has an ambiguous binding {binding:?}"
                );
            }
        }
        Ok(Self {
            entries,
            bindings,
            types: module.types,
        })
    }

    pub(super) fn check(&self, label: &str, source: &str) -> Result<()> {
        let next = Self::read(label, source)?;
        ensure!(
            self.entries == next.entries,
            "{label} entry points changed (expected {:?}, got {:?})",
            self.entries,
            next.entries
        );
        for (key, &(space, ty)) in &self.bindings {
            ensure!(
                next.bindings.get(key).is_some_and(|&(new_space, new_ty)| {
                    space == new_space && self.same_type(ty, &next, new_ty)
                }),
                "{label} @group({}) @binding({}) changed or missing",
                key.group,
                key.binding
            );
        }
        if let Some(key) = next
            .bindings
            .keys()
            .find(|k| !self.bindings.contains_key(k))
        {
            bail!(
                "{label} added @group({}) @binding({})",
                key.group,
                key.binding
            );
        }
        Ok(())
    }

    /// Naga handles are local to each module. Compare resource types by
    /// structure, even when unrelated declarations move the handles around.
    fn same_type(&self, old: Handle<Type>, next: &Self, new: Handle<Type>) -> bool {
        use TypeInner::{Array, BindingArray, Struct};
        let mut work = vec![(old, new)];
        let mut seen = HashSet::new();
        while let Some((a, b)) = work.pop() {
            if !seen.insert((a, b)) {
                continue;
            }
            match (&self.types[a].inner, &next.types[b].inner) {
                (
                    Struct {
                        members: x,
                        span: sx,
                    },
                    Struct {
                        members: y,
                        span: sy,
                    },
                ) => {
                    if sx != sy || x.len() != y.len() {
                        return false;
                    }
                    for (left, right) in x.iter().zip(y) {
                        if left.offset != right.offset || left.name != right.name {
                            return false;
                        }
                        work.push((left.ty, right.ty));
                    }
                }
                (Array { stride: a, .. }, Array { stride: b, .. }) if a != b => return false,
                (
                    Array {
                        base: x, size: sx, ..
                    },
                    Array {
                        base: y, size: sy, ..
                    },
                )
                | (BindingArray { base: x, size: sx }, BindingArray { base: y, size: sy }) => {
                    // A pending length refers to a module-local override.
                    if sx != sy || matches!(sx, ArraySize::Pending(_)) {
                        return false;
                    }
                    work.push((*x, *y));
                }
                (x, y) if x != y => return false,
                _ => {}
            }
        }
        true
    }
}
