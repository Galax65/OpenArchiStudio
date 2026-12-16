"""OAS object compiler and conservative GSM/XML migration. Python 3.10+, standard library."""
from __future__ import annotations

import argparse
import ast
import json
import math
import operator
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

MAX_INPUT = 8 << 20
MAX_STEPS = 4096
MAX_FORMULA = 2048
OPS = {ast.Add: ("+", operator.add), ast.Sub: ("-", operator.sub),
       ast.Mult: ("*", operator.mul), ast.Div: ("/", operator.truediv)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def calc(a, op, b):
    symbol, fn = OPS[op]
    if not isinstance(a, str) and not isinstance(b, str):
        result = fn(a, b)
        require(math.isfinite(result) and abs(result) <= 1e12, "invalid dimension")
        return result
    if (symbol in "+-" and b == 0) or (symbol in "*/" and b == 1):
        return a
    expr = f"({a} {symbol} {b})"
    require(len(expr) <= MAX_FORMULA, "formula too long")
    return expr


def add(a, b):
    return calc(a, ast.Add, b)


class Object:
    """A small, closed grammar. No evaluation of source code or access to Python objects."""

    def __init__(self):
        self.data = {"types": {"Standard": {}}, "parameters": [], "forms": [], "symbols": []}
        self.variables = {}
        self.steps = MAX_STEPS
        self.material = ""

    def expr(self, node):
        if isinstance(node, ast.Name) and node.id in self.variables:
            return self.variables[node.id]
        if isinstance(node, ast.Constant) and type(node.value) in (float, int):
            return calc(node.value, ast.Add, 0)
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, (ast.USub, ast.UAdd)):
            return calc(-1 if isinstance(node.op, ast.USub) else 1, ast.Mult, self.expr(node.operand))
        if isinstance(node, ast.BinOp) and type(node.op) in OPS:
            return calc(self.expr(node.left), type(node.op), self.expr(node.right))
        raise ValueError(f"unsupported expression at line {node.lineno}")

    def emit(self, op, args):
        if op == "surface" and len(args) == 1:
            self.material = args[0]
            return
        if op == "box" and len(args) == 6:
            x, y, z, w, d, h = args
            u, v = add(x, w), add(y, d)
            shape = {"profile": [[x, y], [u, y], [u, v], [x, v]]}
        elif op == "cylinder" and len(args) == 5:
            x, y, z, r, h = args
            shape = {"circle": {"centre": [x, y], "radius": r}}
        elif op == "line" and len(args) == 4:
            self.data["symbols"].append({"line": [args[:2], args[2:]]})
            return
        elif op == "arc" and len(args) == 5:
            x, y, r, a, b = args
            self.data["symbols"].append({"arc": {"centre": [x,y], "radius": r, "from": a, "to": b}})
            return
        else:
            raise ValueError(f"unsupported operation or arity: {op}")
        self.data["forms"].append({**shape, "from": z, "to": add(z, h), "material": self.material})

    def statements(self, nodes):
        for node in nodes:
            self.steps -= 1
            require(self.steps >= 0, "expansion limit")
            if isinstance(node, ast.For) and isinstance(node.target, ast.Name):
                it = node.iter
                require(isinstance(it, ast.Call) and isinstance(it.func, ast.Name) and it.func.id == "range"
                        and not (node.orelse or it.keywords), "expected range")
                count = [self.expr(n) for n in it.args]
                require(1 <= len(count) <= 3 and all(type(v) is int for v in count), "constant range required")
                for i in range(*count):
                    self.variables[node.target.id] = i
                    self.statements(node.body)
                self.variables.pop(node.target.id, None)
                continue
            target = None
            if isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
                target = node.targets[0].id
                if not isinstance(node.value, ast.Call):
                    self.variables[target] = self.expr(node.value)
                    continue
            else:
                require(isinstance(node, ast.Expr), f"unexpected statement at line {node.lineno}")
            call = node.value
            require(isinstance(call, ast.Call) and isinstance(call.func, ast.Name) and not call.keywords, "expected operation")
            op = call.func.id
            if target:
                require(op in ("length", "material") and len(call.args) == 1 and target not in self.variables,
                        f"bad parameter {target}")
                arg = call.args[0]
                default = self.expr(arg) if op == "length" else getattr(arg, "value", None)
                require(isinstance(default, str) == (op == "material") and default is not None, "invalid default")
                field = "Sill Height" if target == "Sill" and self.data.get("category") == "window" else target
                self.variables[target] = field
                self.data["parameters"].append({"name": field, "kind": op, "value": default})
            elif op == "object":
                require("name" not in self.data and len(call.args) == 2, "one object declaration required")
                name, category = (getattr(n, "value", None) for n in call.args)
                require(isinstance(name, str) and name and category in ("generic", "furniture", "door", "window"),
                        "bad object name or category")
                self.data.update(name=name, category=category)
                if category in ("door","window"):
                    self.variables["Wall"] = "Wall Thickness"
                    self.data["operation"] = "swing" if category == "door" else "fixed"
            elif op == "library_id":
                require("name" in self.data and "library_id" not in self.data and len(call.args) == 1,
                        "one library_id after object expected")
                identity = getattr(call.args[0], "value", None)
                require(isinstance(identity, str) and re.fullmatch(r"[a-zA-Z0-9._:-]{1,128}", identity),
                        "invalid library ID")
                self.data["library_id"] = identity
            elif op == "localized_name":
                require("name" in self.data and len(call.args) == 2, "localized_name expects locale and text")
                locale, text = (getattr(n, "value", None) for n in call.args)
                names = self.data.setdefault("localized_names", {})
                require(isinstance(locale, str) and re.fullmatch(r"[a-zA-Z0-9_-]{1,35}", locale)
                        and locale not in names, "invalid or repeated locale")
                require(isinstance(text, str) and text.strip() and text.isprintable()
                        and len(text.strip().encode("utf-8")) <= 512, "invalid localized name")
                names[locale] = text.strip()
            elif op == "surface":
                require(len(call.args) == 1, "surface expects a material")
                arg = call.args[0]
                value = arg.value if isinstance(arg, ast.Constant) else self.expr(arg)
                require(isinstance(value, str), "expected material")
                self.emit(op, [value])
            else:
                self.emit(op, [self.expr(n) for n in call.args])

    def compile(self, source):
        require(len(source) <= MAX_INPUT, "source too large")
        self.statements(ast.parse(source).body)
        require("name" in self.data and (self.data["forms"] or self.data["symbols"]), "no supported geometry")
        return self.data


def translate(name, xml):
    """Emit editable OAS. Stop a script at the first unhandled control/geometry statement."""
    require(len(xml) <= MAX_INPUT and b"<!DOCTYPE" not in xml.upper(), "unsupported XML")
    root = ET.fromstring(xml)
    require(root.tag == "Symbol", "not a library part")
    lines = [f"object({name!r}, 'generic')"]
    # Preserve the source definition across translated files. A zero GUID is a placeholder.
    guid = (root.get("MainGUID") or "").strip("{}").lower()
    if re.fullmatch(r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}", guid) and guid.replace("-", "").strip("0"):
        lines.append(f"library_id('gsm.{guid}')")
    issues = []
    variables = {}
    for item in root.findall("./ParamSection/Parameters/*"):
        key = item.get("Name", "").lower()
        field = {"a": "Width", "b": "Depth", "zzyzx": "Height"}.get(key)
        if item.tag == "Length" and field and item.findtext("Value"):
            mm = float(item.findtext("Value")) * 1000
            require(math.isfinite(mm), "invalid length")
            variables[key] = f"({field}/1000)"
            lines.append(f"{field} = length({mm:g})")
    for section in ("Script_1D", "Script_3D", "Script_2D"):
        script = root.findtext(section, "")
        stack = [("0", "0", "0")]
        for n, line in enumerate(script.splitlines(), 1):
            code = line.partition("!")[0].strip().lower()
            if not code:
                continue
            cmd, _, rest = code.replace("\t"," ").partition(" ")
            if cmd == "end" and not rest.strip():
                break
            if cmd in ("project2","project2{2}","pen","fill","line_type","hotspot","hotspot2","material","resol"):
                issues.append(f"{section}:{n} {cmd} omitted")
                continue
            if re.fullmatch(r"[a-z_]\w*\s*=\s*[-+]?\d+(?:\.\d+)?",code):
                key, value = code.split("=")
                variables[key.strip()] = value.strip()
                continue
            args = [v.strip() for v in rest.split(",")]
            if cmd == "del" and rest.strip().isdigit() and 0 < int(rest) < len(stack):
                del stack[-int(rest):]
                continue
            arity = {"add":3,"addx":1,"addy":1,"addz":1,"add2":2,"block":3,"cylind":2,"line2":4,"rect2":4,"arc2":5}
            if cmd not in arity or len(args)!=arity[cmd] or ":" in rest:
                issues.append(f"{section}:{n} stopped at {cmd[:36]}")
                break
            cleaned = []
            for v in args:
                require(len(v)<=256 and re.fullmatch(r"[a-z_0-9.()+*/ -]+",v), "unsupported GDL operand")
                cleaned.append(re.sub(r"[a-z_]\w*",lambda m:variables.get(m[0],m[0]),v))
            args = [f"({a})*1000" for a in cleaned]
            x,y,z = stack[-1]
            if cmd.startswith("add"):
                delta = ["0","0","0"]
                if cmd in ("add","add2"):
                    delta[:len(args)] = args
                else:
                    delta["xyz".index(cmd[-1])] = args[0]
                point = tuple(f"{a}+{b}" for a,b in zip(stack[-1],delta))
                require(max(map(len,point)) <= MAX_FORMULA, "offset too long")
                stack.append(point)
            elif cmd == "block":
                lines.append(f"box({x},{y},{z},{','.join(args)})")
            elif cmd == "cylind":
                lines.append(f"cylinder({x},{y},{z},{args[1]},{args[0]})")
            elif cmd == "arc2":
                lines.append(f"arc({x}+{args[0]},{y}+{args[1]},{args[2]},{cleaned[3]},{cleaned[4]})")
            else:
                a,b,c,d = args
                edges = [(a,b,c,d)] if cmd == "line2" else [(a,b,c,b),(c,b,c,d),(c,d,a,d),(a,d,a,b)]
                lines.extend(f"line({x}+{u},{y}+{v},{x}+{w},{y}+{h})" for u,v,w,h in edges)
        if section == "Script_1D" and issues:
            raise ValueError("unresolved master script: "+issues[-1])
    if root.findtext("Script_VL","").strip():
        issues.append("parameter script not migrated")
    if root.findtext("Script_UI","").strip():
        issues.append("custom UI not migrated")
    return "\n".join(lines)+"\n", issues, root.get("MainGUID")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    parser.add_argument("out",type=Path,help="new output directory")
    parser.add_argument("--converter",type=Path,default=Path(r"C:\Program Files\Graphisoft\Archicad 27\LP_XMLConverter.exe"))
    parser.add_argument("--allow-partial",action="store_true",help="also export partial results, in a separate directory")
    opts = parser.parse_args()
    require(opts.source.exists(), "missing input")
    files = sorted(p for p in (opts.source.rglob("*") if opts.source.is_dir() else [opts.source])
                   if p.suffix.lower() in (".gsm",".xml",".oas") and p.is_file())
    require(files, "no objects found")
    opts.out.mkdir(exist_ok=False,parents=True)
    report = []
    for path in files:
        key = path.relative_to(opts.source) if opts.source.is_dir() else Path(path.name)
        row = {"file": str(key), "status":"unsupported"}
        report.append(row)
        try:
            require(path.stat().st_size <= MAX_INPUT,"file too large")
            ext = path.suffix.lower()
            if ext == ".oas":
                source, issues = path.read_text(encoding="utf-8-sig"), []
            else:
                with tempfile.TemporaryDirectory() as tmp:
                    xml = path
                    if ext == ".gsm":
                        xml = Path(tmp)/"source.xml"
                        subprocess.run([opts.converter.resolve(),"libpart2xml",path.resolve(),xml],check=True,
                                       timeout=30,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
                    require(xml.stat().st_size <= MAX_INPUT, "XML too large")
                    source, issues, row["guid"] = translate(path.stem,xml.read_bytes())
            row["warnings"] = issues
            compiled = Object().compile(source)
            row.update(status="partial" if issues else "converted",forms=len(compiled["forms"]),symbols=len(compiled["symbols"]))
            if issues and not opts.allow_partial:
                continue
            base = opts.out / row["status"] / key.parent
            base.mkdir(parents=True,exist_ok=True)
            target = base / (key.stem+".bimf")
            require(not target.exists(),"duplicate output name")
            if ext != ".oas":
                (base/(key.stem+".oas")).write_text(source,encoding="utf8")
            target.write_text(json.dumps(compiled,indent=2,ensure_ascii=False,allow_nan=False),encoding="utf8")
            row["output"] = str(target.relative_to(opts.out))
        except (ValueError,TypeError,SyntaxError,ET.ParseError,ArithmeticError,RecursionError,OSError,subprocess.SubprocessError) as err:
            row.update(status="unsupported",reason=str(err)[:300])
    (opts.out/"report.json").write_text(json.dumps(report,indent=2,ensure_ascii=False),encoding="utf8")
    print({k:sum(r["status"]==k for r in report) for k in ("converted","partial","unsupported")})
    return 0 if all("output" in row for row in report) else 2


if __name__ == "__main__":
    raise SystemExit(main())
