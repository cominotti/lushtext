//! Type-AST helpers, recursive alias resolution, and pattern matchers for `lushtext-lint`.

use std::collections::{BTreeMap, HashSet};

use syn::spanned::Spanned;
use syn::{GenericArgument, PathArguments, PathSegment, Type, Visibility};

/// Resolved recursive alias map collected from `type Foo = ...;` in a module scope.
pub type AliasMap<'a> = BTreeMap<String, &'a Type>;

/// Returns `true` when visibility exposes an item beyond its defining module (`pub` or `pub(...)`).
pub fn is_boundary_visibility(vis: &Visibility) -> bool {
    match vis {
        Visibility::Public(_) => true,
        Visibility::Restricted(restricted) => !restricted.path.is_ident("self"),
        Visibility::Inherited => false,
    }
}

/// Returns the 1-based source line for any spanned AST node.
pub fn line_of<T: Spanned>(node: &T) -> usize {
    node.span().start().line
}

/// Extracts the final `PathSegment` of a `Type::Path`, if any.
pub fn last_segment(ty: &Type) -> Option<&PathSegment> {
    if let Type::Path(tp) = ty {
        tp.path.segments.last()
    } else {
        None
    }
}

/// Resolves single-ident local type aliases recursively with cycle detection.
pub fn resolve_alias<'a>(ty: &'a Type, aliases: &'a AliasMap<'a>) -> &'a Type {
    let mut visited = HashSet::new();
    let mut current = ty;
    while let Type::Path(tp) = current
        && tp.qself.is_none()
        && tp.path.segments.len() == 1
    {
        let ident = tp.path.segments[0].ident.to_string();
        if !visited.insert(ident.clone()) {
            break;
        }
        if let Some(target) = aliases.get(&ident) {
            current = target;
        } else {
            break;
        }
    }
    current
}

/// Iterates type arguments inside angle-bracketed generics of the final path segment.
pub fn angle_type_args(ty: &Type) -> Vec<&Type> {
    let Some(seg) = last_segment(ty) else {
        return Vec::new();
    };
    let PathArguments::AngleBracketed(args) = &seg.arguments else {
        return Vec::new();
    };
    args.args
        .iter()
        .filter_map(|arg| match arg {
            GenericArgument::Type(inner) => Some(inner),
            _ => None,
        })
        .collect()
}

/// Unwraps `Rc<T>` or `Arc<T>`, resolving local type aliases as it peels wrappers.
pub fn peel_rc_arc<'a>(ty: &'a Type, aliases: &'a AliasMap<'a>) -> &'a Type {
    let resolved = resolve_alias(ty, aliases);
    if let Some(seg) = last_segment(resolved)
        && matches!(seg.ident.to_string().as_str(), "Rc" | "Arc")
        && let Some(inner) = angle_type_args(resolved).into_iter().next()
    {
        return peel_rc_arc(inner, aliases);
    }
    resolved
}

/// Unwraps `Option<T>`, resolving aliases.
pub fn peel_option<'a>(ty: &'a Type, aliases: &'a AliasMap<'a>) -> Option<&'a Type> {
    let resolved = resolve_alias(ty, aliases);
    let seg = last_segment(resolved)?;
    if seg.ident == "Option" {
        angle_type_args(resolved).into_iter().next()
    } else {
        None
    }
}

/// Unwraps interior-mutability wrappers (`RefCell`, `Cell`, `OnceCell`, `Mutex`, `RwLock`).
pub fn peel_interior_mut<'a>(
    ty: &'a Type,
    aliases: &'a AliasMap<'a>,
) -> Option<(&'a str, &'a Type)> {
    let resolved = resolve_alias(ty, aliases);
    let seg = last_segment(resolved)?;
    let kind = match seg.ident.to_string().as_str() {
        "RefCell" => "RefCell",
        "Cell" => "Cell",
        "OnceCell" => "OnceCell",
        "Mutex" => "Mutex",
        "RwLock" => "RwLock",
        _ => return None,
    };
    let inner = angle_type_args(resolved).into_iter().next()?;
    Some((kind, inner))
}

/// Returns `true` when `ty` (or unwrapped `Rc`/`Arc`) is an interior-mutable field wrapper or Atomic*.
pub fn is_mutable_cell_field(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let peeled = peel_rc_arc(ty, aliases);
    if peel_interior_mut(peeled, aliases).is_some() {
        return true;
    }
    is_atomic_type(peeled)
}

/// Returns `true` when `ty` is `AtomicBool`, `AtomicU*`, `AtomicI*`, or `AtomicUsize`/`AtomicIsize`.
pub fn is_atomic_type(ty: &Type) -> bool {
    let Some(seg) = last_segment(ty) else {
        return false;
    };
    let name = seg.ident.to_string();
    name.starts_with("Atomic")
}

/// Returns `true` when a type resolves recursively to a boxed `Fn`/`FnMut`/`FnOnce` callback
/// inside `RefCell`/`Cell`/`OnceCell`/`Option` (including `Rc<dyn Fn...>` inside optional `RefCell`/`Cell`).
pub fn contains_imp_boxed_callback(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let resolved = resolve_alias(ty, aliases);
    let mut current = peel_rc_arc(resolved, aliases);
    if let Some((_, inner)) = peel_interior_mut(current, aliases) {
        current = resolve_alias(inner, aliases);
    } else if let Some(inner) = peel_option(current, aliases) {
        current = resolve_alias(inner, aliases);
    } else {
        return false;
    }
    if let Some(inner) = peel_option(current, aliases) {
        current = resolve_alias(inner, aliases);
    }
    is_boxed_fn_trait(current, aliases)
}

fn is_boxed_fn_trait(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let resolved = resolve_alias(ty, aliases);
    let Some(seg) = last_segment(resolved) else {
        return false;
    };
    if seg.ident != "Box" {
        return false;
    }
    let Some(inner) = angle_type_args(resolved).into_iter().next() else {
        return false;
    };
    let inner_resolved = resolve_alias(inner, aliases);
    let Type::TraitObject(trait_obj) = inner_resolved else {
        return false;
    };
    trait_obj.bounds.iter().any(|bound| {
        if let syn::TypeParamBound::Trait(tb) = bound
            && let Some(last) = tb.path.segments.last()
        {
            return matches!(last.ident.to_string().as_str(), "Fn" | "FnMut" | "FnOnce");
        }
        false
    })
}

/// Returns `true` if `ty` resolves to an integer primitive type name (`u8`..`usize`, `i8`..`isize`).
pub fn is_integer_primitive(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let resolved = resolve_alias(ty, aliases);
    let Some(seg) = last_segment(resolved) else {
        return false;
    };
    matches!(
        seg.ident.to_string().as_str(),
        "u8" | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
    )
}

/// Returns `true` if `ty` resolves to `bool`.
pub fn is_bool_type(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let resolved = resolve_alias(ty, aliases);
    last_segment(resolved).is_some_and(|seg| seg.ident == "bool")
}

/// Returns `true` if `ty` resolves to `String` or `&str` or `Box<str>` or `Cow<'_, str>`.
pub fn is_string_primitive(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let resolved = resolve_alias(ty, aliases);
    match resolved {
        Type::Reference(tr) => {
            matches!(&*tr.elem, Type::Path(tp) if tp.path.is_ident("str"))
        }
        Type::Path(_) => {
            let Some(seg) = last_segment(resolved) else {
                return false;
            };
            if seg.ident == "String" {
                return true;
            }
            if seg.ident == "Cow" {
                return angle_type_args(resolved)
                    .into_iter()
                    .any(|arg| matches!(arg, Type::Path(tp) if tp.path.is_ident("str")));
            }
            false
        }
        _ => false,
    }
}

/// Classifies `Option<bool>` or `Result<bool, _>` return/field types.
pub fn is_option_or_result_bool(ty: &Type, aliases: &AliasMap<'_>) -> Option<&'static str> {
    let resolved = resolve_alias(ty, aliases);
    let seg = last_segment(resolved)?;
    match seg.ident.to_string().as_str() {
        "Option" => {
            let inner = angle_type_args(resolved).into_iter().next()?;
            is_bool_type(inner, aliases).then_some("Option<bool>")
        }
        "Result" => {
            let inner = angle_type_args(resolved).into_iter().next()?;
            is_bool_type(inner, aliases).then_some("Result<bool, _>")
        }
        _ => None,
    }
}

/// Returns `true` if `ty` resolves to `Option<AtomicBool|AtomicU64|u64>` or `Arc<AtomicU64>` / `AtomicU64`.
pub fn is_raw_generation_type(ty: &Type, aliases: &AliasMap<'_>) -> bool {
    let peeled = peel_rc_arc(ty, aliases);
    let resolved = resolve_alias(peeled, aliases);
    let Some(seg) = last_segment(resolved) else {
        return false;
    };
    matches!(
        seg.ident.to_string().as_str(),
        "u64" | "u32" | "usize" | "AtomicU64" | "AtomicUsize"
    )
}
