#!/usr/bin/env python3
"""Writes the licence texts of the Rust code in the Mac app, for
scripts/make-app.sh to put in the app: THIRD-PARTY-LICENSES.txt for the crates
st80 uses, RUST-LICENSES.txt for the Rust standard library and the crates it
is built from. Run it again after changing dependencies or updating Rust.

    tools/third_party_licenses.py            write both files
    tools/third_party_licenses.py --check    fail if one is out of date

RUST-LICENSES.txt is made from the standard library's source, which Homebrew's
Rust includes and rustup adds with "rustup component add rust-src". (The page
that comes with the compiler, COPYRIGHT-library.html, leaves out crates such as
addr2line, and Homebrew's lists none.) --check only compares its Rust version
with the installed one.

The texts come from the crates' own packages, as cargo downloads them. Where a
crate offers a choice of licences that includes MIT, its MIT text is used.
The crates in NO_FILE come without a licence file; for them the file gives the
licence and authors their Cargo.toml names, and an MIT text kept in
tools/licenses/. Any other crate without a licence file is an error.
"""
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-LICENSES.txt"
RUST_OUT = ROOT / "RUST-LICENSES.txt"
TARGET = "aarch64-apple-darwin"
RULE = "=" * 78
OBJC2 = "https://github.com/madsmtm/objc2"
# Repository of the crate -> its text in tools/licenses/.
NO_FILE = {OBJC2: "objc2-MIT.txt", "http://github.com/SSheldon/rust-dispatch": None}


def run(*command):
    # The bootstrap setting lets cargo read the standard library's manifests.
    env = dict(os.environ, RUSTC_BOOTSTRAP="1")
    return subprocess.run(
        command, cwd=ROOT, env=env, check=True, stdout=subprocess.PIPE, text=True
    ).stdout


def kept(name):
    """A text from tools/licenses/."""
    return (ROOT / "tools/licenses" / name).read_text(encoding="utf-8").strip()


def linked(*select):
    """The packages from crates.io that the selected one links on the Mac,
    without build tools and proc macros."""
    metadata = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked",
                              "--filter-platform", TARGET,
                              *(a for a in select if a not in ("-p", "st80"))))
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    tree = run("cargo", "tree", "--locked", *select, "--target", TARGET,
               "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}")
    found = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    found = (packages[n, v[1:]] for n, v in sorted(found))
    return [p for p in found if p["source"]]


def texts(package):
    """The licence texts of one crate, without the ones we need not choose."""
    folder = pathlib.Path(package["manifest_path"]).parent
    files = sorted(
        f for f in folder.iterdir()
        if f.is_file() and re.match(r"(licen[cs]e|copying|notice|unlicense)", f.name, re.I)
        and f.suffix != ".spdx"
    )
    mit = [f for f in files if "MIT" in f.name.upper()]
    if mit and " AND " not in package["license"]:
        files = mit + [f for f in files if re.search("third|notice", f.name, re.I)]
    return [f.read_text(encoding="utf-8").strip() for f in files]


def plain_mit(copyright):
    return copyright + "\n" + kept("objc2-MIT.txt").split("\n", 1)[1]


def section(title, found):
    return RULE + "\n" + title + "\n" + RULE + "\n\n" + ("\n\n" + "-" * 78 + "\n\n").join(found)


def sections(packages):
    """A section for each different set of licence texts."""
    groups = {}
    for package in packages:
        found = texts(package)
        note = ""
        if not found:
            repository = package["repository"]
            if repository not in NO_FILE:
                sys.exit(f"{package['name']} {package['version']} has no licence file; see NO_FILE")
            authors = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"])
            note = "; no licence file in the package" + (f"; authors: {authors}" if authors else "")
            name = NO_FILE[repository]
            found = [kept(name) if name else plain_mit(f"Copyright {authors}")]
        line = (f"{package['name']} {package['version']} ({package['license']}{note})\n"
                f"  {package['repository']}")
        groups.setdefault(tuple(found), []).append(line)
    return [section("\n".join(crates), found) for found, crates in groups.items()]


def join(parts):
    text = "\n\n".join(parts)
    return "\n".join(line.rstrip() for line in text.splitlines()) + "\n"


def build():
    return join([
        "Third-party licences\n\n"
        "The st80 app contains the Rust crates below, each group followed by its\n"
        "licence text. RUST-LICENSES.txt has those of the Rust standard library, which\n"
        "is also in the app. Generated by tools/third_party_licenses.py; do not edit.",
        *sections(linked("-p", "st80")),
    ])


def rust_header():
    version = run("rustc", "--version").split()[1]
    return (
        "Rust standard library licences\n\n"
        f"The st80 app contains the standard library of Rust {version} and the crates\n"
        "it is built from. Generated by tools/third_party_licenses.py; do not edit."
    )


def build_rust():
    library = pathlib.Path(run("rustc", "--print", "sysroot").strip()) / "lib/rustlib/src/rust/library"
    if not library.is_dir():
        sys.exit(f"no {library}: run rustup component add rust-src")

    def source(name):
        return (library / name).read_text(encoding="utf-8").strip()

    return join([
        rust_header(),
        section("The Rust standard library (MIT OR Apache-2.0)\n"
                "  https://github.com/rust-lang/rust", [kept("rust-MIT.txt")]),
        section("Its Unicode tables, library/core/src/unicode (Unicode-3.0)", [kept("Unicode-3.0.txt")]),
        section("Its backtrace crate, library/backtrace (MIT OR Apache-2.0)", [source("backtrace/LICENSE-MIT")]),
        section("Its channels, library/std/src/sync/mpmc (MIT OR Apache-2.0)",
                [plain_mit("Copyright (c) 2019 The Crossbeam Project Developers")]),
        section("Its portable-simd crate (MIT OR Apache-2.0)", [source("portable-simd/LICENSE-MIT")]),
        section("Its stdarch crate (MIT OR Apache-2.0)", [source("stdarch/LICENSE-MIT")]),
        section("Its compiler-builtins and libm crates\n"
                "  (MIT AND Apache-2.0 WITH LLVM-exception)",
                [source("compiler-builtins/LICENSE.txt"), source("compiler-builtins/libm/LICENSE.txt")]),
        *sections(linked("--manifest-path", str(library / "sysroot/Cargo.toml"),
                         "--features", "backtrace")),
    ])


def main():
    if sys.argv[1:] == ["--check"]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != build():
            sys.exit(f"{OUT.name} is out of date: run tools/third_party_licenses.py")
        if not RUST_OUT.exists() or not RUST_OUT.read_text(encoding="utf-8").startswith(rust_header()):
            sys.exit(f"{RUST_OUT.name} is for another Rust version: run tools/third_party_licenses.py")
    elif sys.argv[1:]:
        sys.exit(__doc__)
    else:
        OUT.write_text(build(), encoding="utf-8")
        RUST_OUT.write_text(build_rust(), encoding="utf-8")


main()
