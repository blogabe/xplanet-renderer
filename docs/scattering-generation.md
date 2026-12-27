# Offline Rayleigh table generation
The standalone command is intentionally separate from scene loading or rendering.
It uses the original scattering recipe syntax and existing numerical algorithm.
It does not fetch files, generate on demand, change the working scene, or revive
legacy command arguments in the installed renderer.

From an existing local project, preflight the recipe first:

```sh
xplanet2 --generate-scattering-tables scattering/earthRayleigh --project-root . --check
```

The versioned JSON result reports the checked integration-step count, coefficient
count, exact decoded coefficient bytes, upper bound on encoded table bytes,
recipe SHA-256, and expected total file count. Preflight reads only the recipe;
it does not promise that arbitrary physical parameters will yield finite
coefficients.

Generate into a **new** directory with an existing parent:

```sh
xplanet2 --generate-scattering-tables scattering/earthRayleigh --project-root . \
  --output-dir scattering/generated-earth
```

The complete result includes an identical copy of the input recipe and all 181
disk and 181 limb phases (363 regular files). Keeping the recipe adjacent to its
tables permits later use with a qualified native Rayleigh scene. The command
reports actual aggregate bytes after verifying every decoded table and publishing
the directory exclusively. Existing destinations, symlinks, path escapes,
colliding table templates, and unsupported atomic directory publication are
refused. The input recipe is never overwritten. On an ordinary error, temporary
outputs owned by this invocation are removed; an interrupted process can leave
a hidden `.xplanet-scattering-*` directory in the output parent. No existing
directory is recursively removed. The copied source must still match its initial
identity and contents before publication.

## Supported limits
- A 64 KiB, UTF-8 recipe with strictly increasing incidence (0–180 degrees),
  emission (0–90 degrees), and nonnegative tangent-height axes, each 2–1024
  entries. All five generation parameter families must be present once.
- Three wavelengths and positive finite physical parameters. The existing
  numerical integration range requires radius/scale height at most 1,400;
  each path has at most 200,000 integration subdivisions.
- A checked, factored ceiling of 3.5 billion quadrature steps per set. It uses
  eligible phase and angle combinations and actual path subdivision counts,
  not the worst tangent length at every angle. This admits the stock Earth
  recipe (3,311,087,016 steps on the qualified Apple-silicon lane).
- Max 16 MiB per encoded table, 256 MiB for decoded coefficients, and 256 MiB
  for the complete encoded set including the recipe; nonfinite or negative
  results are refused.
- Binary tables retain the original native-endian, native-size header and f64
  coefficients. The six target architectures are 64-bit; cross-target numerical
  qualification is separate. PNG preserves the original 32-bit RGBA encoding
  of coefficients in [0,1]; values outside that representation are refused.
- Portable ASCII table filenames; neither generated family may collide with
  the other, or with the recipe copy, even under case-folding. Paths are
  project-relative, and dependencies and output parents must be real local
  project paths, not symbolic links or directory junctions.

The Apple-silicon original comparison is in
[`reference/receipts/scattering-generation-1.6.2.json`](../reference/receipts/scattering-generation-1.6.2.json).
The offline generator gate compares every coefficient exactly; the optional
independent 1.6.2 executable also verifies generated coefficients live and
proves an observable rendered difference versus disabled scattering. This
qualification is not a blanket claim about every atmosphere recipe or target.


The full stock Earth recipe was also generated independently on Apple silicon:
all 12,614,976 binary coefficients and all 362 table files match 1.6.2 bit for
bit. The 363-file complete set is exactly 100,933,287 bytes. To replay this
more expensive witness, add the pinned original recipe to the offline
reference checker:

```sh
python3 -B reference/check-scattering-generation.py /path/to/xplanet \
  --stock-recipe /path/to/original/earthRayleigh
```

Add `--oracle /path/to/original/xplanet` to also regenerate the independent
1.6.2 tables and rerun the original render controls. The receipt binds the
stock recipe SHA-256; a different recipe is not silently compared against
these hashes.
