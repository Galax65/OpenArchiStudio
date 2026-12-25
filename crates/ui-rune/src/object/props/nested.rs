//! A nested instance selected (egui's `editor/nested.rs`): its type (any nested object's), Constraints (its Work Plane, X, Y, Offset and
//! Angle, each with "="), Graphics (Visible with "=") and its object's parameters under their groups, each set here (a number, words, or
//! "=" tied to one of the host's) or left as its type has it. An edit is one `nested_instance` patch.

use std::collections::BTreeMap;

use openarchistudio_core::object::nested::find;
use openarchistudio_core::object::{Expr, Kind as Holds, Parameter, PartPlacement, Under, Val};
use serde_json::{Map, Value, json};

use super::form::host_label;
use super::num::{self, MAX_TYPED, number_text};
use super::{Ctx, Edit, Field, Group, Panel, Row, part, stale, visible_json};
use crate::lang::{t, tf};

/// Every type of every nested object, as the Type list offers them: the object and the type.
pub fn types_of(ctx: &Ctx) -> Vec<(String, String)> {
    ctx.object.nested.iter().flat_map(|n| n.object.types.keys().map(move |ty| (n.name.clone(), ty.clone()))).collect()
}

/// A parameter of the nested object as the instance has it: what the instance sets, else what its type gives it.
fn value_of(inst: &PartPlacement, own: &BTreeMap<String, Val>, name: &str) -> Expr {
    inst.params.get(name).cloned().unwrap_or_else(|| match own.get(name) {
        Some(Val::Number(x)) => Expr::Number(*x),
        Some(Val::Text(s)) => Expr::Formula(s.clone()),
        None => Expr::Number(0.0),
    })
}

/// The row of one of the nested object's own parameters: words (a material, text or a URL) or a number, tied or not.
fn param_row(ctx: &Ctx, inst: &PartPlacement, own: &BTreeMap<String, Val>, p: &Parameter) -> Row {
    let field = Field::NestedParam(p.name.clone());
    let value = value_of(inst, own, &p.name);
    if !p.kind.text() {
        return ctx.number(&p.name, field, &value, p.kind, None).named(&p.name);
    }
    let words = match &value {
        Expr::Formula(s) => s.clone(),
        Expr::Number(x) => number_text(*x),
    };
    let bound = ctx.bound(&value, p.kind);
    let row = if bound {
        let held = match ctx.values.get(words.trim()) {
            Some(Val::Text(m)) => m.clone(),
            _ => words.clone(),
        };
        Row::read(&p.name, held)
    } else if p.kind.entry().is_some() {
        let names = ctx.entries.listed(p.kind);
        let current = names.iter().position(|m| *m == words);
        Row::choice(field.clone(), &p.name, current, names)
    } else {
        Row::text(field.clone(), &p.name, words)
    };
    row.named(&p.name).tied(field, p.kind, bound)
}

pub fn panel(ctx: &Ctx, i: usize) -> Option<Panel> {
    let inst = ctx.object.nested_instances.get(i)?;
    let types = types_of(ctx);
    let now = types.iter().position(|(f, ty)| *f == inst.object && *ty == inst.type_name);
    let shown = format!("{} : {}", inst.object, inst.type_name);
    let mut kind = Row::choice(Field::NestedType, "Type", now, types.iter().map(|(f, ty)| format!("{f} : {ty}")).collect());
    kind.shown = shown.clone();
    let constraints = vec![
        kind,
        Row::read("Work Plane", host_label(ctx, &inst.host)),
        ctx.number("X", Field::NestedX, &inst.at[0], Holds::Length, None),
        ctx.number("Y", Field::NestedY, &inst.at[1], Holds::Length, None),
        ctx.number("Offset", Field::NestedOffset, &inst.offset, Holds::Length, None),
        ctx.number("Angle", Field::NestedAngle, &inst.angle, Holds::Angle, None),
    ];
    let graphics = vec![ctx.visible(Field::NestedVisible, inst.visible.as_ref())];
    let mut groups = vec![Group::new("Constraints", constraints), Group::new("Graphics", graphics)];
    // Its object's parameters, as Revit lists a nested instance's: under their groups, those that may be set from here.
    if let Some(n) = find(&ctx.object.nested, &inst.object) {
        let own = n.object.values(&inst.type_name, &BTreeMap::new()).unwrap_or_default();
        for under in Under::listed(n.object.parameters.iter().map(Parameter::group)) {
            let rows: Vec<Row> = n
                .object
                .parameters
                .iter()
                .filter(|p| p.group() == under && p.formula.is_none() && !p.reporting && p.kind != Holds::ObjectVariant)
                .map(|p| param_row(ctx, inst, &own, p))
                .collect();
            if !rows.is_empty() {
                groups.push(Group { key: under.label().to_string(), name: t(under.label()).to_string(), rows });
            }
        }
    }
    Some(Panel { heading: shown, groups, notes: Vec::new() })
}

/// What instance `inst` holds in an expression `field`: a parameter it does not set is what its type gives it.
pub fn expr(ctx: &Ctx, inst: &PartPlacement, field: &Field) -> Option<Expr> {
    match field {
        Field::NestedX => inst.at.first().cloned(),
        Field::NestedY => inst.at.get(1).cloned(),
        Field::NestedOffset => Some(inst.offset.clone()),
        Field::NestedAngle => Some(inst.angle.clone()),
        Field::NestedVisible => Some(inst.visible.clone().unwrap_or(Expr::Number(1.0))),
        Field::NestedParam(name) => {
            let own = find(&ctx.object.nested, &inst.object).and_then(|n| n.object.values(&inst.type_name, &BTreeMap::new()).ok());
            Some(value_of(inst, &own.unwrap_or_default(), name))
        }
        _ => None,
    }
}

/// The `nested_instance` patch that gives expression `field` of `inst` the value `e`; a Visible given a number is a tick.
pub fn expr_patch(inst: &PartPlacement, field: &Field, e: Expr) -> Result<Value, String> {
    let fields = match field {
        Field::NestedX | Field::NestedY => {
            let k = usize::from(*field == Field::NestedY);
            let mut at = inst.at.clone();
            *at.get_mut(k).ok_or_else(stale)? = e;
            json!({"at": at})
        }
        Field::NestedOffset => json!({"offset": num::json(&e)}),
        Field::NestedAngle => json!({"angle": num::json(&e)}),
        Field::NestedVisible => match &e {
            Expr::Number(x) => json!({"visible": visible_json(*x != 0.0)}),
            _ => json!({"visible": num::json(&e)}),
        },
        Field::NestedParam(name) => json!({"values": { name: num::json(&e) }}),
        _ => return Err(stale()),
    };
    Ok(json!({"nested_instance": part(inst.id, inst.guid, fields)?}))
}

/// The patch an edit of a nested instance's row makes.
pub fn patch(ctx: &Ctx, i: usize, field: &Field, edit: Edit) -> Result<Value, String> {
    let inst = ctx.object.nested_instances.get(i).ok_or_else(stale)?;
    let kind_of = |name: &str| {
        find(&ctx.object.nested, &inst.object).and_then(|n| n.object.parameters.iter().find(|p| p.name == name)).map(|p| p.kind)
    };
    match (field, edit) {
        (Field::NestedType, Edit::Choice(k)) => {
            let types = types_of(ctx);
            let (object, ty) = types.get(k).ok_or_else(stale)?;
            let mut fields = Map::new();
            fields.insert("object".into(), json!(object));
            fields.insert("variant".into(), json!(ty));
            // Another object's: what it set of the one before that this one hasn't goes.
            if *object != inst.object
                && let Some(n) = find(&ctx.object.nested, object)
            {
                let gone: Map<String, Value> = inst
                    .params
                    .keys()
                    .filter(|k| !n.object.parameters.iter().any(|p| p.name == **k))
                    .map(|k| (k.clone(), Value::Null))
                    .collect();
                if !gone.is_empty() {
                    fields.insert("values".into(), Value::Object(gone));
                }
            }
            Ok(json!({"nested_instance": part(inst.id, inst.guid, Value::Object(fields))?}))
        }
        (Field::NestedX | Field::NestedY | Field::NestedOffset, Edit::Text(s)) => {
            expr_patch(inst, field, Expr::Number(num::typed(Holds::Length, s, ctx.units)?))
        }
        (Field::NestedAngle, Edit::Text(s)) => expr_patch(inst, field, Expr::Number(num::typed(Holds::Angle, s, ctx.units)?)),
        (Field::NestedVisible, Edit::Check(on)) => expr_patch(inst, field, Expr::Number(f64::from(u8::from(on)))),
        (Field::NestedParam(name), Edit::Text(s)) => match kind_of(name) {
            Some(kind) if kind.text() && s.chars().count() <= MAX_TYPED => expr_patch(inst, field, Expr::Formula(s.trim().to_string())),
            Some(kind) if kind.text() => Err(tf("`{}` is too long", &["…"])),
            Some(kind) => expr_patch(inst, field, Expr::Number(num::typed(kind, s, ctx.units)?)),
            None => Err(stale()),
        },
        (Field::NestedParam(name), Edit::Choice(k)) => {
            let kind = kind_of(name).filter(|kind| kind.entry().is_some()).ok_or_else(stale)?;
            let name = ctx.entries.listed(kind).into_iter().nth(k).ok_or_else(stale)?;
            expr_patch(inst, field, Expr::Formula(name))
        }
        _ => Err(stale()),
    }
}
