#!/usr/bin/env python3
"""Generate PORT_SPEC/inventory/*.tsv from the pinned upstream Hermes checkout.

Usage (stdlib only, never imports or executes upstream code):

    python3 -I scripts/inventory/generate.py /path/to/hermes-agent-upstream
    python3 -I scripts/inventory/generate.py /path/to/hermes-agent-upstream --check

Without --check the TSVs are (re)written. Rows are merged by `id`: the hand-edited
`status`, `port_ref` and `notes` columns of existing rows are preserved, new
upstream ids are appended with status `none`, and ids that vanished from the
upstream are kept with the note `[not in pinned upstream]` so humans can decide.

With --check nothing is written; the exit code is 1 when the upstream yields ids
missing from the TSVs (or the TSVs hold stale ids not produced by the upstream),
and 0 otherwise. CI may lack the upstream checkout, so run it locally.
"""

from __future__ import annotations

import ast
import re
import sys
from pathlib import Path

PINNED = "403e21026342e4fb5856fee10926213e10b9e678"
HEADER = ["id", "kind", "upstream_source", "status", "port_ref", "notes"]
STALE_NOTE = "[not in pinned upstream]"
HTTP = {"GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "WEBSOCKET", "*"}
SKIP_DIRS = {
    "tests", "tests-js", "test", "node_modules", "__pycache__", ".git", "website",
    "ui-tui", "web", "apps", "venv", ".venv", "evals", "docs",
}


class Rows:
    """Ordered id -> (kind, source) map for one TSV."""

    def __init__(self) -> None:
        self.rows: dict[str, tuple[str, str, str]] = {}

    def add(self, rid: str, kind: str, source: str, note: str = "") -> None:
        self.rows.setdefault(rid, (kind, source, note))


def py_files(root: Path, *subs: str):
    for sub in subs:
        base = root / sub
        if base.is_file():
            yield base
            continue
        for p in sorted(base.rglob("*.py")):
            rel = p.relative_to(root).parts
            if any(part in SKIP_DIRS for part in rel[:-1]) or p.name.startswith("test_"):
                continue
            yield p


def parse(path: Path):
    try:
        return ast.parse(path.read_text(encoding="utf-8", errors="replace"))
    except (SyntaxError, ValueError):
        return None


def const_str(node) -> str | None:
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        return node.value
    return None


def kw(call: ast.Call, name: str):
    for k in call.keywords:
        if k.arg == name:
            return k.value
    return None


def rel(root: Path, p: Path) -> str:
    return str(p.relative_to(root))


# ---------------------------------------------------------------- tools

def gen_tools(root: Path) -> Rows:
    out = Rows()
    for p in py_files(root, "tools", "plugins", "agent", "gateway", "hermes_cli", "tui_gateway", "cron"):
        tree = parse(p)
        if tree is None:
            continue
        for node in ast.walk(tree):
            if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)):
                continue
            attr = node.func.attr
            if attr not in ("register", "register_tool"):
                continue
            recv = ast.unparse(node.func.value)
            if attr == "register" and not re.search(r"registry$", recv):
                continue
            name_node = kw(node, "name")
            tool_node = kw(node, "toolset")
            if name_node is None and node.args:
                name_node = node.args[0]
            if tool_node is None and len(node.args) > 1:
                tool_node = node.args[1]
            name = const_str(name_node) if name_node is not None else None
            if not name:
                continue
            toolset = const_str(tool_node) if tool_node is not None else None
            out.add(f"tool:{name}", "tool", rel(root, p), f"toolset={toolset or '?'}")
    # OpenAI-format schema dicts ({"name", "description", "parameters"}) cover tools whose
    # registration loops over names (kanban) or that are injected rather than registered.
    for p in py_files(root, "tools", "plugins"):
        tree = parse(p)
        if tree is None:
            continue
        for node in ast.walk(tree):
            if isinstance(node, ast.Dict):
                keys = {const_str(k): v for k, v in zip(node.keys, node.values) if k is not None}
                if {"name", "description", "parameters"} <= keys.keys():
                    n = const_str(keys["name"])
                    if n and re.fullmatch(r"[a-z][a-z0-9_]*", n):
                        out.add(f"tool:{n}", "tool", rel(root, p), "toolset=? (schema dict)")
    # Injected (not registered) tools that have no static schema dict.
    out.add("tool:message_agent", "tool", "tools/message_agent_tool.py", "toolset=? (injected, not registered)")
    # Anything a toolset lists that no registration or schema produced (dynamic registration).
    for rid, (kind, src, _n) in gen_toolsets(root).rows.items():
        if kind == "toolset_tool":
            t = rid.split("/", 1)[1]
            out.add(f"tool:{t}", "tool", src, "toolset=? (listed in toolsets.py; dynamic registration)")
    return out


# ---------------------------------------------------------------- toolsets

def _eval_list(node, env: dict, core: list[str] | None):
    """Best-effort evaluation of a list expression to list[str]; None if dynamic."""
    if isinstance(node, (ast.List, ast.Tuple, ast.Set)):
        res = []
        for e in node.elts:
            s = const_str(e)
            if s is None:
                return None
            res.append(s)
        return res
    if isinstance(node, ast.Name):
        v = env.get(node.id)
        return list(v) if isinstance(v, list) else None
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
        a, b = _eval_list(node.left, env, core), _eval_list(node.right, env, core)
        return None if a is None or b is None else a + b
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
        if node.func.id == "list" and node.args:
            return _eval_list(node.args[0], env, core)
        if node.func.id == "_core_without" and core is not None:
            excl = {const_str(a) for a in node.args}
            kanban = True
            k = kw(node, "kanban")
            if isinstance(k, ast.Constant):
                kanban = bool(k.value)
            return [t for t in core if t not in excl and (kanban or not t.startswith("kanban_"))]
    return None


def gen_toolsets(root: Path) -> Rows:
    out = Rows()
    src = "tools/toolsets.py"
    tree = parse(root / src)
    if tree is not None:
        env: dict = {}
        core: list[str] | None = None
        for stmt in tree.body:
            if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 and isinstance(stmt.targets[0], ast.Name):
                tname = stmt.targets[0].id
                val = _eval_list(stmt.value, env, core)
                if val is not None:
                    env[tname] = val
                    if tname == "_HERMES_CORE_TOOLS":
                        core = val
                if tname == "TOOLSETS" and isinstance(stmt.value, ast.Dict):
                    for k, v in zip(stmt.value.keys, stmt.value.values):
                        name = const_str(k)
                        if name is None:
                            continue
                        out.add(f"toolset:{name}", "toolset", src)
                        if isinstance(v, ast.Call) and isinstance(v.func, ast.Name):
                            tools = None
                            if v.func.id == "_ts":
                                targ = kw(v, "tools") or (v.args[1] if len(v.args) > 1 else None)
                                tools = _eval_list(targ, env, core) if targ is not None else []
                                inc = kw(v, "includes") or (v.args[2] if len(v.args) > 2 else None)
                                for i in (_eval_list(inc, env, core) or []) if inc is not None else []:
                                    out.add(f"toolset-include:{name}/{i}", "toolset_include", src)
                            elif v.func.id == "_bundle":
                                extras = v.args[1] if len(v.args) > 1 else kw(v, "extras")
                                ex = _eval_list(extras, env, core) if extras is not None else []
                                tools = (core or []) + (ex or [])
                            for t in tools or []:
                                out.add(f"toolset-tool:{name}/{t}", "toolset_tool", src)
    dsrc = "toolset_distributions.py"
    dtree = parse(root / dsrc)
    if dtree is not None:
        for stmt in dtree.body:
            if (isinstance(stmt, ast.Assign) and isinstance(stmt.targets[0], ast.Name)
                    and stmt.targets[0].id == "DISTRIBUTIONS" and isinstance(stmt.value, ast.Dict)):
                for k in stmt.value.keys:
                    name = const_str(k)
                    if name:
                        out.add(f"distribution:{name}", "toolset_distribution", dsrc)
    return out


# ---------------------------------------------------------------- CLI subcommands

def gen_cli(root: Path) -> Rows:
    out = Rows()
    files = list(py_files(root, "hermes_cli/subcommands")) + [root / "hermes_cli/_parser.py"]
    for p in files:
        tree = parse(p)
        if tree is None:
            continue
        for fn in [n for n in ast.walk(tree) if isinstance(n, ast.FunctionDef)]:
            env: dict[str, tuple[str, str]] = {}
            stmts = sorted(
                (n for n in ast.walk(fn) if isinstance(n, (ast.Assign, ast.Expr))),
                key=lambda n: (n.lineno, n.col_offset),
            )
            for st in stmts:
                value = st.value
                if not (isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute)):
                    continue
                recv = value.func.value
                rname = recv.id if isinstance(recv, ast.Name) else None
                if value.func.attr == "add_subparsers":
                    parent = env.get(rname, ("parser", ""))[1] if rname else ""
                    if isinstance(st, ast.Assign) and isinstance(st.targets[0], ast.Name):
                        env[st.targets[0].id] = ("subs", parent)
                elif value.func.attr == "add_parser" and value.args:
                    name = const_str(value.args[0])
                    if not name:
                        continue
                    parent = env.get(rname, ("subs", ""))[1] if rname else ""
                    path = f"{parent} {name}".strip()
                    out.add(f"cli:{path}", "cli_subcommand", rel(root, p))
                    al = kw(value, "aliases")
                    if isinstance(al, (ast.List, ast.Tuple)):
                        for a in al.elts:
                            s = const_str(a)
                            if s:
                                out.add(f"cli-alias:{parent} {s}".replace(": ", ":"), "cli_alias", rel(root, p), f"alias of {path}")
                    if isinstance(st, ast.Assign) and isinstance(st.targets[0], ast.Name):
                        env[st.targets[0].id] = ("parser", path)
    return out


# ---------------------------------------------------------------- slash commands

def gen_slash(root: Path) -> Rows:
    out = Rows()
    src = "hermes_cli/commands.py"
    tree = parse(root / src)
    if tree is None:
        return out
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "CommandDef":
            name = const_str(node.args[0]) if node.args else const_str(kw(node, "name"))
            if not name:
                continue
            cat = const_str(node.args[2]) if len(node.args) > 2 else const_str(kw(node, "category"))
            flags = [f for f in ("cli_only", "gateway_only") if isinstance(kw(node, f), ast.Constant) and kw(node, f).value]
            out.add(f"slash:{name}", "slash_command", src, ";".join([f"category={cat}"] + flags))
            al = kw(node, "aliases")
            if isinstance(al, (ast.Tuple, ast.List)):
                for a in al.elts:
                    s = const_str(a)
                    if s:
                        out.add(f"slash-alias:{s}", "slash_alias", src, f"alias of {name}")
    return out


# ---------------------------------------------------------------- config keys

KEY_RE = re.compile(r"^(\s*)(#\s)?([A-Za-z_][A-Za-z0-9_.\-]*):(?:\s+(.*?))?\s*$")


def gen_config(root: Path) -> Rows:
    out = Rows()
    src = "cli-config.yaml.example"
    lines = (root / src).read_text(encoding="utf-8", errors="replace").splitlines()
    stack: list[tuple[int, str]] = []  # (indent, key) of uncommented keys
    for line in lines:
        m = KEY_RE.match(line)
        if not m:
            continue
        indent, commented, key, value = len(m.group(1)), bool(m.group(2)), m.group(3), m.group(4) or ""
        if commented:
            # Commented-out example key: only accept lowercase identifiers with a short scalar value.
            if not re.fullmatch(r"[a-z][a-z0-9_]*", key) or len(value) > 60 or " - " in value:
                continue
            if key in {"e_g", "note", "example", "default", "options", "see", "usage"}:
                continue
        # Sibling at the same indent closes deeper context.
        base = indent if not commented else indent  # '# ' prefix does not shift key column
        while stack and stack[-1][0] >= base:
            stack.pop()
        path = ".".join([k for _, k in stack] + [key])
        v = re.sub(r"\s+#.*$", "", value).strip()
        kind = "config_key_commented" if commented else "config_key"
        if not v or v.startswith("&") or v in ("|", ">", "|-", ">-"):
            if not commented:
                stack.append((base, key))
        note = f"default={v}" if v and v not in ("|", ">", "|-", ">-") else ""
        out.add(f"config:{path}", kind, src, note)
        if not commented and not v:
            pass
    return out


# ---------------------------------------------------------------- env vars

ENV_NAME = re.compile(r"^[A-Z][A-Z0-9_]{2,}$")
ENV_FUNCS = {"getenv", "get_env_value", "get_env", "_getenv", "env_get"}


def _env_name_from_call(node: ast.Call) -> str | None:
    f = node.func
    name = None
    if isinstance(f, ast.Attribute) and f.attr in ("get", "pop", "setdefault") and ast.unparse(f.value) in ("os.environ", "environ"):
        name = const_str(node.args[0]) if node.args else None
    elif isinstance(f, ast.Attribute) and f.attr in ENV_FUNCS:
        name = const_str(node.args[0]) if node.args else None
    elif isinstance(f, ast.Name) and f.id in ENV_FUNCS:
        name = const_str(node.args[0]) if node.args else None
    return name


def gen_env(root: Path) -> Rows:
    found: dict[str, list[str]] = {}

    def note(name: str, path: str) -> None:
        if ENV_NAME.match(name):
            found.setdefault(name, [])
            if path not in found[name]:
                found[name].append(path)

    for p in py_files(root, "."):
        tree = parse(p)
        if tree is None:
            continue
        rp = rel(root, p)
        for node in ast.walk(tree):
            n = None
            if isinstance(node, ast.Call):
                n = _env_name_from_call(node)
            elif isinstance(node, ast.Subscript) and ast.unparse(node.value) in ("os.environ", "environ"):
                n = const_str(node.slice)
            elif isinstance(node, ast.Compare) and len(node.ops) == 1 and isinstance(node.ops[0], (ast.In, ast.NotIn)):
                if ast.unparse(node.comparators[0]) in ("os.environ", "environ"):
                    n = const_str(node.left)
            if n:
                note(n, rp)
    ex = root / ".env.example"
    if ex.exists():
        for line in ex.read_text(errors="replace").splitlines():
            m = re.match(r"^#?\s*([A-Z][A-Z0-9_]{2,})=", line)
            if m:
                note(m.group(1), ".env.example")
    out = Rows()
    for name in sorted(found):
        files = sorted(found[name])
        extra = f" (+{len(files) - 1} more)" if len(files) > 1 else ""
        out.add(f"env:{name}", "env_var", files[0] + extra)
    return out


# ---------------------------------------------------------------- providers / platforms / plugins

def _yaml_scalar(text: str, key: str) -> str:
    m = re.search(rf"^{key}:\s*(.+?)\s*$", text, re.M)
    return m.group(1).strip("'\"") if m else ""


def gen_providers(root: Path) -> Rows:
    out = Rows()
    base = root / "plugins/model-providers"
    for d in sorted(p for p in base.iterdir() if p.is_dir() and p.name != "__pycache__"):
        out.add(f"provider:{d.name}", "provider_plugin", rel(root, d))
        init = d / "__init__.py"
        tree = parse(init) if init.exists() else None
        if tree is not None:
            for node in ast.walk(tree):
                if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id.endswith("Profile"):
                    n = const_str(kw(node, "name"))
                    if n:
                        out.add(f"provider-profile:{n}", "provider_profile", rel(root, init), f"plugin={d.name}")
    for p in sorted((root / "hermes_cli").glob("auth*.py")):
        out.add(f"auth-flow:{p.stem}", "auth_flow", rel(root, p))
    return out


def gen_platforms(root: Path) -> Rows:
    out = Rows()
    base = root / "plugins/platforms"
    for d in sorted(p for p in base.iterdir() if p.is_dir() and p.name != "__pycache__"):
        out.add(f"platform:{d.name}", "platform_plugin", rel(root, d))
    for p in sorted((root / "gateway/platforms").glob("*.py")):
        if p.name in ("base.py",) or p.name.startswith("base_"):
            continue
        text = p.read_text(errors="replace")
        if re.search(r"^class \w*(Adapter|Platform)\w*\(", text, re.M):
            out.add(f"gateway-platform:{p.stem}", "gateway_platform", rel(root, p))
    return out


def gen_plugins(root: Path) -> Rows:
    out = Rows()
    base = root / "plugins"
    for y in sorted(base.rglob("plugin.yaml")):
        rp = y.parent.relative_to(root)
        if any(part in SKIP_DIRS for part in rp.parts):
            continue
        text = y.read_text(errors="replace")
        kind = _yaml_scalar(text, "kind") or "plugin"
        out.add(f"plugin:{'/'.join(rp.parts[1:])}", f"plugin_{kind}", str(rp))
    for d in sorted(p for p in base.iterdir() if p.is_dir() and p.name != "__pycache__"):
        out.add(f"plugin-group:{d.name}", "plugin_group", rel(root, d))
    return out


# ---------------------------------------------------------------- routes / rpc

def gen_routes(root: Path) -> Rows:
    out = Rows()
    deco = {"get", "post", "put", "delete", "patch", "websocket", "head", "options"}
    for p in list(py_files(root, "gateway/platforms")) + list(py_files(root, "hermes_cli")):
        rp = rel(root, p)
        if not (rp.startswith("gateway/platforms/") or "web_server" in rp or "web_routers" in rp
                or rp.endswith("plugin_host_child.py")):
            continue
        tree = parse(p)
        if tree is None:
            continue
        prefixes: dict[str, str] = {}
        for node in ast.walk(tree):
            if (isinstance(node, ast.Assign) and isinstance(node.value, ast.Call)
                    and ast.unparse(node.value.func).endswith("APIRouter") and isinstance(node.targets[0], ast.Name)):
                pre = const_str(kw(node.value, "prefix")) or ""
                prefixes[node.targets[0].id] = pre
        for node in ast.walk(tree):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                for d in node.decorator_list:
                    if (isinstance(d, ast.Call) and isinstance(d.func, ast.Attribute) and d.func.attr in deco
                            and d.args and const_str(d.args[0]) is not None):
                        recv = ast.unparse(d.func.value)
                        path = prefixes.get(recv, "") + const_str(d.args[0])
                        out.add(f"route:{d.func.attr.upper()} {path}", "http_route", rp)
            if isinstance(node, ast.Tuple) and len(node.elts) >= 2:
                m, pth = const_str(node.elts[0]), const_str(node.elts[1])
                if m in HTTP and pth and pth.startswith("/"):
                    out.add(f"route:{m} {pth}", "http_route", rp)
            if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
                a = node.func.attr
                if a in ("add_get", "add_post", "add_put", "add_delete", "add_patch") and node.args:
                    s = const_str(node.args[0])
                    if s:
                        out.add(f"route:{a[4:].upper()} {s}", "http_route", rp)
                elif a == "add_route" and len(node.args) >= 2:
                    m, s = const_str(node.args[0]), const_str(node.args[1])
                    if m and s:
                        out.add(f"route:{m.upper()} {s}", "http_route", rp)
                elif a == "add_api_route" and node.args:
                    s = const_str(node.args[0])
                    if s:
                        out.add(f"route:API {s}", "http_route", rp)
    return out


def gen_rpc(root: Path) -> Rows:
    out = Rows()
    for p in py_files(root, "tui_gateway"):
        tree = parse(p)
        if tree is None:
            continue
        for node in ast.walk(tree):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                for d in node.decorator_list:
                    if isinstance(d, ast.Call) and isinstance(d.func, ast.Name) and d.func.id == "method" and d.args:
                        s = const_str(d.args[0])
                        if s:
                            out.add(f"rpc:{s}", "rpc_method", rel(root, p))
    return out


GENERATORS = {
    "tools": gen_tools,
    "toolsets": gen_toolsets,
    "cli_subcommands": gen_cli,
    "slash_commands": gen_slash,
    "config_keys": gen_config,
    "env_vars": gen_env,
    "providers": gen_providers,
    "platforms": gen_platforms,
    "gateway_routes": gen_routes,
    "rpc_methods": gen_rpc,
    "plugins": gen_plugins,
}


# ---------------------------------------------------------------- TSV io

def clean(s: str) -> str:
    return s.replace("\t", " ").replace("\n", " ").strip()


def read_tsv(path: Path) -> dict[str, list[str]]:
    existing: dict[str, list[str]] = {}
    if not path.exists():
        return existing
    for i, line in enumerate(path.read_text(encoding="utf-8").splitlines()):
        if i == 0 or not line.strip():
            continue
        cols = line.split("\t")
        cols += [""] * (len(HEADER) - len(cols))
        existing[cols[0]] = cols[: len(HEADER)]
    return existing


def merge(rows: Rows, existing: dict[str, list[str]]) -> list[list[str]]:
    result = []
    for rid, (kind, source, note) in sorted(rows.rows.items()):
        old = existing.get(rid)
        if old:
            status, port_ref, notes = old[3] or "none", old[4], old[5]
        else:
            status, port_ref, notes = "none", "", clean(note)
        result.append([rid, kind, source, status, port_ref, notes])
    for rid, old in sorted(existing.items()):
        if rid not in rows.rows:
            notes = old[5] if STALE_NOTE in old[5] else (old[5] + " " + STALE_NOTE).strip()
            result.append([old[0], old[1], old[2], old[3], old[4], notes])
    return result


def main(argv: list[str]) -> int:
    args = [a for a in argv if not a.startswith("--")]
    check = "--check" in argv
    if len(args) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    root = Path(args[0]).resolve()
    head_file = root / ".git" / "HEAD"
    if head_file.exists():
        try:
            import subprocess

            head = subprocess.run(
                ["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True, check=False
            ).stdout.strip()
            if head and head != PINNED:
                print(f"warning: upstream HEAD {head} != pinned {PINNED}", file=sys.stderr)
        except OSError:
            pass
    out_dir = Path(__file__).resolve().parents[2] / "PORT_SPEC" / "inventory"
    out_dir.mkdir(parents=True, exist_ok=True)
    missing_total = 0
    for name, gen in GENERATORS.items():
        rows = gen(root)
        path = out_dir / f"{name}.tsv"
        existing = read_tsv(path)
        if check:
            missing = sorted(set(rows.rows) - set(existing))
            stale = sorted(set(existing) - set(rows.rows))
            for m in missing:
                print(f"{name}.tsv: missing id {m}")
            for s in stale:
                if STALE_NOTE not in existing[s][5]:
                    print(f"{name}.tsv: stale id {s}")
            missing_total += len(missing)
            continue
        merged = merge(rows, existing)
        text = "\t".join(HEADER) + "\n" + "".join("\t".join(clean(c) for c in r) + "\n" for r in merged)
        path.write_text(text, encoding="utf-8")
        print(f"{name}.tsv: {len(merged)} rows")
    if check:
        print(f"check: {missing_total} missing id(s)")
        return 1 if missing_total else 0
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
