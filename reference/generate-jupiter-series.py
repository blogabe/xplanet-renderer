"""Transcribe the grouped E5 Galilean satellite series."""
from argparse import ArgumentParser
import ast
from importlib.util import spec_from_file_location, module_from_spec
from pathlib import Path
import re

parser=ArgumentParser(description=__doc__)
parser.add_argument("source",type=Path)
args=parser.parse_args()
source=(args.source/"src/libephemeris/libmoons/jupiter.cpp").read_text()
# Share the explicit-rounding expression translator with the GUST86 series.
spec=spec_from_file_location("expressions",Path(__file__).with_name("generate-uranus-series.py"))
trans=module_from_spec(spec)
spec.loader.exec_module(trans)
print("// Generated from Xplanet 1.6.2 by reference/generate-jupiter-series.py.")
print("// E5 theory, Lieske (1998).")
print("#![allow(unused_parens, unused_variables, clippy::double_parens)]")
print("use crate::{projection::{Rounding,multiply_add}, jupiter_moons::{JupiterMoon,Arguments}};")
print("pub(super) fn terms(moon: JupiterMoon, component: usize, a: Arguments, mode: Rounding) -> f64 {")
print("    let m = |a,b,c| multiply_add(mode,a,b,c);")
print("    let Arguments {l:[l1,l2,l3,l4], node:[om1,om2,om3,om4], psi, gp, g, phi, peri:[pi1,pi2,pi3,pi4], phase:[phi1,phi2,phi3,phi4], pij, pig2} = a;")
print("    let mut sum=0.;")
print("    match (moon,component) {")
for planet, case in re.findall(r"case (IO|EUROPA|GANYMEDE|CALLISTO):(.*?)\bbreak;",source,re.S):
    for index, table_name in enumerate(("XI","U","Z")):
        table=re.search(rf"double {table_name}\[\w+\]\[2\] = \{{(.*?)\}};",case,re.S)[1]
        print(f"        (JupiterMoon::{planet.title()}, {index}) => {{")
        for weight, phase in re.findall(r"\{([^,]+),([^}]+)\}",table):
            w=repr(float(weight))
            n=ast.parse(phase.strip().rstrip(","),mode="eval").body
            print(f"            sum=m({w},({trans.expr(n)}).{'cos' if index==0 else 'sin'}(),sum);")
        print("        }")
print("        _ => unreachable!(),")
print("    }")
print("    sum*1e-7")
print("}")
