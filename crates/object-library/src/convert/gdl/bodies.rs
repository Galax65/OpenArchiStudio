//! Bind indexed bodies to the detailed model's local coordinate system.
//! Only simple, straight-line placements are eligible. No macro is run.
use super::*;
use crate::solid::Body;
use frame::product;

#[derive(Clone)]
struct Placement {
    scale: [String; 3],
    at: [String; 3],
}

impl Placement {
    fn shift(&mut self, axis: usize, amount: &str) {
        self.at[axis] = add(&self.at[axis], &product(&self.scale[axis], &mm(amount)));
    }

    fn cylinder(&self, height: &str, radius: &str) -> Value {
        // A circular profile becomes an ellipse under independent scaling.
        let mut top = self.clone();
        top.shift(2, height);
        let ring: Vec<_> = (0..36)
            .map(|i| {
                let (s, c) = (std::f64::consts::TAU * f64::from(i) / 36.).sin_cos();
                [0, 1].map(|k| {
                    let t = [c, s][k];
                    let r = product(&mm(radius), &self.scale[k]);
                    if t.abs() < 1e-10 { self.at[k].clone() } else { add(&self.at[k], &product(&r, &t.to_string())) }
                })
            })
            .collect();
        json!({"profile":ring,"from":self.at[2],"to":top.at[2]})
    }
}

pub(crate) fn placements(source: &str, bodies: &[Body], budget: &mut Budget) -> Result<Vec<Value>> {
    let mut b = Builder::new();
    for (field, name) in [("a", "Width"), ("b", "Depth"), ("zzyzx", "Height")] {
        b.vars.insert(field.into(), format!("({name} / 1000)"));
    }
    let mut stack = vec![Placement { scale: ["1".into(), "1".into(), "1".into()], at: ["0".into(), "0".into(), "0".into()] }];
    let mut material = String::new();
    let mut forms = Vec::new();
    let mut has_body = false;
    let mut skip = false;
    for (line_no, statement) in flow::lines(source)? {
        let line = statement.trim().to_ascii_lowercase();
        let (op, args) = line.split_once(char::is_whitespace).unwrap_or((&line, ""));
        let args = args.trim();
        if skip {
            match op {
                "end" | "shadow" | "pen" | "material" | "call" => (),
                "endif" => skip = false,
                _ => return Err("unsupported alternate detail branch".into()),
            }
            continue;
        }
        if forms.is_empty() && stack.len() == 1 {
            let compact: String = line.split_whitespace().collect();
            // The project selects the detailed representation. Reject other
            // control flow rather than reading a partial assembly.
            if matches!(
                compact.as_str(),
                "if_idetlevel3d=detlevel_3d_draftthen" | "if_idetlevel3d=detlevel_3d_offthen" | "ifgs_shadow=0then"
            ) {
                skip = true;
                continue;
            }
            if matches!(compact.as_str(), "_idetlevel3d=detlevel_3d_detailed" | "returned_parameters_idetlevel3d")
                || op == "call" && compact.starts_with("call\"detlevelfunctionmacro\"parameters")
            {
                continue;
            }
        }
        // A hotspot and its counter increment can share a source line.
        // Only fold local numeric assignments. Never overwrite an input.
        if let Some((name, rhs)) = line.split_once('=') {
            let name = name.trim();
            if name.len() > 64
                || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || matches!(name, "a" | "b" | "zzyzx")
                || b.vars.len() > 128
            {
                return Err("unsupported assembly assignment".into());
            }
            let value = expr::expr(&b, rhs.trim())?;
            b.vars.insert(name.to_owned(), number(&value)?.to_string());
            continue;
        }
        match op {
            "end" => break,
            "hotspot" | "pen" => continue,
            "shadow" => {
                shadow(&mut b, args)?;
                continue;
            }
            "material" if !args.is_empty() && args.len() <= 96 && args.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') => {
                material = args.to_owned();
                continue;
            }
            "del" => {
                let n = args.parse::<usize>().map_err(|_| "dynamic transform count")?;
                if n == 0 || n >= stack.len() {
                    return Err("invalid transform count".into());
                }
                stack.truncate(stack.len() - n);
                continue;
            }
            _ => (),
        }
        let mut frame = stack.last().ok_or("missing transform")?.clone();
        let args = operands(&mut b, args, &mut Default::default()).map_err(|why| format!("3DSC:{line_no} {op}: {why}"))?;
        let mut form = match (op, args.as_slice()) {
            ("binary", [mode, flag, index]) if mode == "0" && flag == "1" => {
                let body = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|i| bodies.get(i))
                    .ok_or("invalid binary body index")?;
                if !body.closed {
                    return Err("open 3DBN body".into());
                }
                budget.take(body.triangles.len() * 512)?;
                has_body = true;
                json!({"mesh":body.triangles, "mesh_transform":[frame.scale,frame.at]})
            }
            ("cylind", [height, radius]) => frame.cylinder(height, radius),
            _ => {
                match (op, args.as_slice()) {
                    ("add", [x, y, z]) => {
                        for (k, v) in [x, y, z].into_iter().enumerate() {
                            frame.shift(k, v)
                        }
                    }
                    ("addx" | "addy" | "addz", [d]) => frame.shift((op.as_bytes()[3] - b'x') as usize, d),
                    ("mulx" | "muly" | "mulz", [s]) => {
                        let k = (op.as_bytes()[3] - b'x') as usize;
                        frame.scale[k] = product(&frame.scale[k], s);
                    }
                    _ => return Err("unsupported binary assembly".into()),
                }
                if stack.len() >= 64 || frame.at.iter().chain(&frame.scale).any(|s| s.len() > 256) {
                    return Err("binary placement limit".into());
                }
                stack.push(frame);
                continue;
            }
        };
        if forms.len() >= 128 {
            return Err("binary assembly limit".into());
        }
        form["material"] = json!(material);
        shadowed(&b, &mut form)?;
        forms.push(form);
    }
    if skip || !has_body {
        return Err("missing detailed binary geometry".into());
    }
    Ok(forms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_shadow_settings_follow_the_binary_body_and_reset_on_the_next_directive() {
        let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
        let bodies = [Body { triangles: vec![[[0.; 3]; 3]], closed: true }];
        let code = "SHADOW OFF, OFF\nbinary 0,1,1\nshadow auto\nbinary 0,1,1";
        let forms = placements(code, &bodies, &mut budget).unwrap();
        assert_eq!(forms[0]["shadow"], json!({"cast":"off","receive":false}));
        assert_eq!(forms[1]["shadow"], json!({"cast":"auto","receive":true}));
        assert!(placements("shadow off,auto\nbinary 0,1,1", &bodies, &mut budget).is_err());
    }

    #[test]
    fn counter_on_a_hotspot_line_does_not_change_the_body_placement() {
        let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
        let bodies = [Body { triangles: vec![[[0.; 3]; 3]], closed: true }];
        let code = "counter = 4\nhotspot 0,0,0,counter : counter = counter+1\nmulx a/2\naddz 0.02\nbinary 0,1,1";
        let forms = placements(code, &bodies, &mut budget).unwrap();
        let transform = &forms[0]["mesh_transform"];
        assert!(transform[0][0].as_str().unwrap().contains("Width"));
        assert_eq!(transform[1][2], "20");
        for bad in ["binary 0,1,2", "del 1\nbinary 0,1,1", "a=1\nbinary 0,1,1", "binary 0,1,1\ncall \"other\""] {
            assert!(placements(bad, &bodies, &mut budget).is_err());
        }
    }
}
