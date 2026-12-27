//! Native interpretation of the polygon data commands. A channel belongs to one script.
//! No extension is discovered, loaded or called. Operations outside this subset stop translation.
use super::*;
use orthogonal::Polygon;
use std::rc::Rc;

mod orthogonal;

const MAX_CONTAINERS: usize = 16;
const MAX_POLYGONS: usize = 64;
const MAX_VERTICES: usize = 128;

type Container = Vec<(String, Rc<Polygon>)>;

/// Conditional returns can retain a previous set of containers.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Channel(Option<Rc<Session>>);

#[derive(Clone, Default, PartialEq)]
struct Session {
    handle: usize,
    containers: BTreeMap<String, Container>,
    source: String,
    destination: String,
    // OffsetParams serves both single edges and complete contours. Keep the
    // distance at the time it is assigned, including any live input formula.
    offset: Option<(usize, String)>,
    generated: usize,
}

fn text(b: &Builder, raw: &str) -> Result<String> {
    let value = string(&expr::rhs(b, raw)?)?;
    if !expr::settled(b, &value) || value.len() > 256 || value.chars().any(char::is_control) {
        return Err("unsupported polygon name".into());
    }
    Ok(value)
}

fn count(b: &Builder, raw: &str) -> Result<usize> {
    b.fixed(&expr::rhs(b, raw)?, "dynamic polygon index")
}

pub(super) fn call(value: &str) -> Option<(&str, &str)> {
    let (verb, inner) = value.trim().strip_suffix(')')?.split_once('(')?;
    let verb = verb.trim();
    (verb.eq_ignore_ascii_case("initaddonscope") || verb.eq_ignore_ascii_case("callfunction")).then_some((verb, inner))
}

impl Channel {
    fn session(&mut self, b: &Builder, raw: &str) -> Result<&mut Rc<Session>> {
        let handle = count(b, raw)?;
        self.0.as_mut().filter(|s| s.handle == handle).ok_or_else(|| "invalid polygon channel".into())
    }

    pub(super) fn command(&mut self, b: &mut Builder, verb: &str, args: &[&str]) -> Result<()> {
        if let ("closeaddonscope", [channel]) = (verb, args) {
            self.session(b, channel)?;
            self.0 = None;
            return Ok(());
        }
        let ("preparefunction", [channel, function, object, params @ ..]) = (verb, args) else {
            return Err("unsupported polygon command".into());
        };
        let session = self.session(b, channel)?;
        let (function, object) = (text(b, function)?.to_ascii_lowercase(), text(b, object)?);
        Rc::make_mut(session).prepare(b, &function, object, params)
    }

    pub(super) fn assign(&mut self, b: &mut Builder, key: String, verb: &str, inner: &str, opened: &mut Option<usize>) -> Result<()> {
        let value = self.function(b, verb, &arguments(inner)?, opened)?;
        Binding::Number(value.to_string()).set(&mut b.vars, key)
    }

    fn function(&mut self, b: &mut Builder, verb: &str, args: &[&str], opened: &mut Option<usize>) -> Result<usize> {
        if verb.eq_ignore_ascii_case("initaddonscope") {
            let [extension, name, params] = args else { return Err("unsupported function initaddonscope".into()) };
            if self.0.is_some()
                || !text(b, extension)?.eq_ignore_ascii_case("PolyOperations")
                || !text(b, name)?.is_empty()
                || !text(b, params)?.is_empty()
            {
                return Err("unsupported function initaddonscope".into());
            }
            b.step()?;
            // Replaying the same opening on another coordinate path must
            // charge the step again, but still identify the same session.
            let handle = *opened.get_or_insert(b.steps);
            self.0 = Some(Rc::new(Session { handle, ..Session::default() }));
            return Ok(handle);
        }
        let [channel, function, object, out] = args else { return Err("unsupported polygon function".into()) };
        let session = self.session(b, channel)?;
        let out = expr::key(b, out)?;
        if b.vars.get(&format!("array:{out}")).map(String::as_str) != Some("0") {
            return Err("expected dynamic polygon output array".into());
        }
        let (function, object) = (text(b, function)?, text(b, object)?);
        let (kind, values) = match function.to_ascii_lowercase().as_str() {
            "getsourcepolygons" | "getdestinationpolygons" if object.is_empty() => {
                let key = if function.eq_ignore_ascii_case("getsourcepolygons") { &session.source } else { &session.destination };
                ("string:", session.container(key)?.iter().map(|(name, _)| name.clone()).collect())
            }
            "getvertices" => ("", session.result(&object)?.vertices()),
            "getcontourends" => ("", session.result(&object)?.ends()),
            "getinhedgeinfos" => ("", session.result(&object)?.infos()),
            _ => ("string:", Rc::make_mut(session).operate(b, &function, &object)?),
        };
        let n = if function.eq_ignore_ascii_case("getcontourends") && values.len() > 1 { values.len() - 1 } else { values.len() };
        b.steps += values.len();
        b.step()?;
        let cells = values.into_iter().enumerate().map(|(i, v)| (kind, format!("[{}]", i + 1), v)).collect();
        Binding::Array("0".into(), None, cells).set(&mut b.vars, out)?;
        Ok(n)
    }
}

impl Session {
    fn container(&self, key: &str) -> Result<&Container> {
        self.containers.get(key).ok_or_else(|| "unknown polygon container".into())
    }

    fn polygon(&self, key: &str, id: &str) -> Result<&Polygon> {
        let list = self.container(key)?;
        list.iter().find(|(name, _)| name == id).map(|(_, p)| p.as_ref()).ok_or_else(|| "unknown polygon".into())
    }

    fn result(&self, name: &str) -> Result<&Polygon> {
        self.polygon(&self.destination, name)
    }

    fn insert(&mut self, source: bool, name: String, poly: Polygon) -> Result<()> {
        if self.containers.values().map(Vec::len).sum::<usize>() >= MAX_POLYGONS {
            return Err("polygon count limit".into());
        }
        let key = if source { &self.source } else { &self.destination };
        let list = self.containers.get_mut(key).ok_or("unknown polygon container")?;
        if name.is_empty() || name.contains('/') || list.iter().any(|(id, _)| id == &name) {
            return Err("invalid or duplicate polygon name".into());
        }
        list.push((name, Rc::new(poly)));
        Ok(())
    }

    fn prepare(&mut self, b: &mut Builder, function: &str, name: String, args: &[&str]) -> Result<()> {
        match (function, args) {
            ("store", _) => self.insert(true, name, store(b, args)?),
            ("dispose", [container]) => {
                let key = text(b, container)?;
                let list = self.containers.get_mut(&key).ok_or("unknown polygon container")?;
                let index = list.iter().position(|(id, _)| id == &name).ok_or("unknown polygon")?;
                list.remove(index);
                Ok(())
            }
            ("offsetparams", [item, distance]) if name.is_empty() => {
                let distance = reckon::known(b, &expr::rhs(b, distance)?);
                if distance.starts_with('"') || distance.parse::<f64>().is_ok_and(|x| !x.is_finite()) {
                    return Err("invalid polygon offset".into());
                }
                self.offset = Some((count(b, item)?, distance));
                Ok(())
            }
            (_, [empty]) if !name.is_empty() && text(b, empty)?.is_empty() => {
                if function == "createcontainer" {
                    if self.containers.len() >= MAX_CONTAINERS || self.containers.contains_key(&name) {
                        return Err("invalid polygon container".into());
                    }
                    self.containers.insert(name, Vec::new());
                    return Ok(());
                }
                self.container(&name)?;
                match function {
                    "emptycontainer" => self.containers.get_mut(&name).ok_or("unknown polygon container")?.clear(),
                    "setsourcecontainer" => self.source = name,
                    "setdestinationcontainer" => self.destination = name,
                    "deletecontainer" => {
                        self.containers.remove(&name);
                        if self.source == name {
                            self.source.clear();
                        }
                        if self.destination == name {
                            self.destination.clear();
                        }
                    }
                    _ => return Err("unsupported polygon container command".into()),
                }
                Ok(())
            }
            _ => Err("unsupported polygon operation parameters".into()),
        }
    }

    fn operate(&mut self, b: &mut Builder, function: &str, object: &str) -> Result<Vec<String>> {
        self.container(&self.destination)?;
        let source = |name| self.polygon(&self.source, name)?.single();
        let output = if function.eq_ignore_ascii_case("OffsetEdge") {
            let (edge, distance) = self.offset.as_ref().ok_or("missing polygon offset parameters")?;
            let distance = b.fixed::<f64>(distance, "dynamic polygon offset")?;
            vec![source(object)?.offset(b, *edge, distance)?]
        } else if function.eq_ignore_ascii_case("ResizeContour") {
            let (contour, distance) = self.offset.as_ref().ok_or("missing polygon offset parameters")?;
            if *contour != 1 {
                return Err("invalid polygon contour index".into());
            }
            vec![source(object)?.resize_rectangle(b, distance)?]
        } else if let Some((a, c)) = function.split_once('/')
            && object.is_empty()
        {
            source(a.trim())?.clip(b, source(c.trim())?, false)?
        } else if let Some((a, c)) = function.split_once(" - ")
            && object.is_empty()
        {
            source(a.trim())?.clip(b, source(c.trim())?, true)?
        } else {
            return Err("unsupported polygon operation".into());
        };
        let mut ids = Vec::new();
        for poly in output {
            self.generated += 1;
            let name = format!("resPolygon{}", self.generated);
            self.insert(false, name.clone(), poly)?;
            ids.push(name);
        }
        Ok(ids)
    }
}

/// A short plan polygon may mark its closing vertex with a conditional
/// -1 instead of adding a duplicate corner. With at most four straight
/// vertices there is no second ring. Keep each possible closing point
/// visible only on the branch that reaches it.
pub(super) fn closings(b: &Builder, points: &[String]) -> Option<Vec<Option<String>>> {
    if !matches!(points.len(), 9 | 12) {
        return None;
    }
    let mut tests = Vec::new();
    for row in points.as_chunks::<3>().0 {
        if row[2] == "0" {
            tests.push(None);
            continue;
        }
        let raw = b.shared.formula(&row[2]);
        let expression = raw.as_deref().unwrap_or(&row[2]);
        let args = arguments(expression.strip_prefix("if").and_then(algebra::inner)?).ok()?;
        let test = match args.as_slice() {
            [test, "-1", "0"] => test.to_string(),
            [test, "0", "-1"] => flow::negated(test),
            _ => return None,
        };
        tests.push(Some(test));
    }
    tests.iter().any(Option::is_some).then_some(tests)
}

/// The choice of an edge tag is independent of the contour topology.
/// Keep bounded selections of integer tags until the consuming script
/// reads them. Do not treat arbitrary scalar formulas as integers.
fn edge_info(b: &Builder, value: &str) -> Result<String> {
    fn integers(b: &Builder, value: &str, left: &mut usize) -> Option<()> {
        *left = left.checked_sub(1)?;
        if value.parse::<i32>().is_ok() {
            return Some(());
        }
        let stored = b.shared.formula(value);
        let source = stored.as_deref().unwrap_or(value);
        let args = arguments(source.strip_prefix("if").and_then(algebra::inner)?).ok()?;
        let [_, yes, no] = args.as_slice() else { return None };
        integers(b, yes, left)?;
        integers(b, no, left)
    }
    if integers(b, value, &mut 32).is_some() {
        return b.shared.keep(value.to_owned());
    }
    Ok(b.fixed::<i32>(value, "dynamic polygon edge information")?.to_string())
}

fn store(b: &mut Builder, args: &[&str]) -> Result<Polygon> {
    let [vertices, contours, points, ends, extra @ ..] = args else { return Err("invalid polygon store".into()) };
    let rows = expr::rhs(b, vertices)?;
    let n = b.fixed::<usize>(&rows, "dynamic polygon index").inspect_err(|_| {
        // A branch can leave a different number of rows in each table.
        // Ask the view to retry the originating decision, never to select a
        // length in the joined storage. Each path must recreate its channel,
        // vertices, contour end and edge data and pass all the checks below.
        if !b.shared.on || b.shared.choice.borrow().is_some() {
            return;
        }
        let local = b.shared.formula(&rows);
        let size = local.as_deref().unwrap_or(&rows);
        // A queue can contain several scalars per vertex. The branch
        // determines NSP, while Store receives NSP / record width. Replay
        // both entire paths, including their arrays and contour ends.
        let size = match algebra::sides(size) {
            Some((count, "/", width)) if width.parse::<usize>().is_ok_and(|n| n != 0) => count,
            _ => size,
        };
        let packed = b.shared.formula(size);
        let size = packed.as_deref().unwrap_or(size);
        if let Some(parts) = size.strip_prefix("if(").and_then(|s| s.strip_suffix(')'))
            && let Ok(parts) = arguments(parts)
            && let [test, _, _] = parts.as_slice()
        {
            b.choose(test);
        }
    })?;
    let rings = count(b, contours)?;
    if !(4..=MAX_VERTICES).contains(&n) || !(1..=2).contains(&rings) {
        return Err("unsupported polygon size or holes".into());
    }
    let array = |b: &mut Builder, raw: &str, rows: usize, columns: usize| -> Result<Vec<String>> {
        let name = expr::key(b, raw)?;
        let array = cells::spread_with_size(b, &name)?.ok_or("missing polygon input array")?;
        if array.size != [rows, columns] {
            return Err("unexpected polygon array dimensions".to_string());
        }
        Ok(array.values)
    };
    let points = array(b, points, n, 3)?;
    let ends = array(b, ends, rings, 1)?;
    let end = b.fixed::<usize>(&ends[0], "dynamic polygon end")?;
    let (default, marks) = match extra {
        [] => (0, vec![String::from("0"); n]),
        [default, infos] => {
            let default = b.fixed::<i32>(&expr::rhs(b, default)?, "dynamic polygon edge default")?;
            let infos = array(b, infos, n, 1)?.iter().map(|v| edge_info(b, v)).collect::<Result<_>>()?;
            (default, infos)
        }
        _ => return Err("invalid polygon edge information".into()),
    };
    if rings == 1 {
        return Polygon::read(b, &points, end, default, &marks);
    }
    if end < 5 || end > n.saturating_sub(5) || b.fixed::<usize>(&ends[1], "dynamic polygon end")? != n {
        return Err("invalid polygon contour ends".into());
    }
    let outer = Polygon::read(b, &points[..3 * end], end, default, &marks[..end])?;
    let inner = Polygon::read(b, &points[3 * end..], n - end, default, &marks[end..])?;
    outer.with_hole(b, inner)
}
