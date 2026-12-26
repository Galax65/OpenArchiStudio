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
    offset: Option<(usize, f64)>,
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

    pub(super) fn function(&mut self, b: &mut Builder, verb: &str, args: &[&str]) -> Result<usize> {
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
            self.0 = Some(Rc::new(Session { handle: b.steps, ..Session::default() }));
            return Ok(b.steps);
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
            "getcontourends" => ("", vec![session.result(&object)?.end().to_string()]),
            "getinhedgeinfos" => ("", session.result(&object)?.infos()),
            _ => ("string:", Rc::make_mut(session).operate(b, &function, &object)?),
        };
        let n = values.len();
        b.steps += n;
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
            ("offsetparams", [edge, distance]) if name.is_empty() => {
                let distance = b.fixed::<f64>(&expr::rhs(b, distance)?, "dynamic polygon offset")?;
                if !distance.is_finite() {
                    return Err("invalid polygon offset".into());
                }
                self.offset = Some((count(b, edge)?, distance));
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
        let source = |name| self.polygon(&self.source, name);
        let output = if function.eq_ignore_ascii_case("OffsetEdge") {
            let (edge, distance) = self.offset.ok_or("missing polygon offset parameters")?;
            vec![source(object)?.offset(b, edge, distance)?]
        } else if let Some((a, c)) = function.split_once('/')
            && object.is_empty()
        {
            source(a.trim())?.intersect(b, source(c.trim())?)?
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
    if !(4..=MAX_VERTICES).contains(&n) || count(b, contours)? != 1 {
        return Err("unsupported polygon size or holes".into());
    }
    let array = |b: &mut Builder, raw: &str, rows: usize, columns: usize| {
        let name = expr::key(b, raw)?;
        let shape = b.vars.get(&format!("array:{name}")).ok_or("missing polygon input array")?;
        let cols = shape.split_once(',').map_or(1, |(_, n)| n.parse().unwrap_or(0));
        if cols != columns {
            return Err("unexpected polygon array dimensions".to_string());
        }
        cells::spread(b, &name)?.filter(|values| values.len() == rows * columns).ok_or_else(|| "invalid polygon array size".into())
    };
    let points = array(b, points, n, 3)?;
    let ends = array(b, ends, 1, 1)?;
    let end = b.fixed::<usize>(&ends[0], "dynamic polygon end")?;
    let (default, marks) = match extra {
        [] => (0, vec![0; n]),
        [default, infos] => {
            let default = b.fixed::<i32>(&expr::rhs(b, default)?, "dynamic polygon edge default")?;
            let infos =
                array(b, infos, n, 1)?.iter().map(|v| b.fixed::<i32>(v, "dynamic polygon edge information")).collect::<Result<_>>()?;
            (default, infos)
        }
        _ => return Err("invalid polygon edge information".into()),
    };
    Polygon::read(b, &points, end, default, &marks)
}
