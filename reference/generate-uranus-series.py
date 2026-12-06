"""Transcribe the grouped GUST86 longitude and inclination series."""
from argparse import ArgumentParser
import ast
from pathlib import Path
import re


def product(node):
    return isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mult)


def expr(node):
    if isinstance(node, ast.Name):
        return node.id.lower()
    if isinstance(node, ast.Constant):
        return repr(float(node.value))
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.USub):
        return f"(-{expr(node.operand)})"
    if isinstance(node, ast.Call) and node.func.id in ("sin", "cos"):
        return f"({expr(node.args[0])}).{node.func.id}()"
    if isinstance(node, ast.BinOp):
        a, b = node.left, node.right
        if isinstance(node.op, (ast.Add, ast.Sub)):
            subtract = isinstance(node.op, ast.Sub)
            if product(a):
                addend = f"-({expr(b)})" if subtract else expr(b)
                return f"m({expr(a.left)}, {expr(a.right)}, {addend})"
            if product(b):
                fn = "-" if subtract else ""
                return f"m({fn}({expr(b.left)}), {expr(b.right)}, {expr(a)})"
            return f"({expr(a)} {'-' if subtract else '+'} {expr(b)})"
        if isinstance(node.op, ast.Mult):
            return f"({expr(a)} * {expr(b)})"
    raise ValueError(ast.dump(node))


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    args=parser.parse_args()
    src=(args.source/"src/libephemeris/libmoons/uranus.cpp").read_text()
    t0=src.index("    switch (b)")
    data=src[t0:src.index("    default:",t0)]
    print("// Generated from Xplanet 1.6.2 GUST86 by reference/generate-uranus-series.py.")
    print("#![allow(unused_parens, clippy::double_parens)]")
    print("use crate::{projection::{Rounding,multiply_add}, uranus_moons::UranusMoon};")
    print("pub(super) fn elements(moon: UranusMoon, t: f64, n: [f64;5], e: [f64;5], i: [f64;5], mode: Rounding) -> [f64;6] {")
    print("    let m = |a,b,c| multiply_add(mode,a,b,c);")
    for prefix in ("n","e","i"):
        print("    let ["+", ".join(f"{prefix}{n}" for n in range(1,6))+f"]={prefix};")
    print("    match moon {")
    for name, rows in re.findall(r"case (\w+):(.*?)GMS = [^;]+;", data, re.S):
        print(f"        UranusMoon::{name.title()} => [")
        for letter, equation in re.findall(r"(\w) = (.*?);", rows, re.S):
            assert letter in "NLKHQP"
            equation=" ".join(equation.split()).replace("-    ","-")
            # C++ initial negative terms may separate their unary minus and number.
            node=ast.parse(equation,mode="eval").body
            print("            "+expr(node)+",")
        print("        ],")
    print("    }\n}")


if __name__=="__main__":
    main()
