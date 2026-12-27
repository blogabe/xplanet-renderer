//! Strict standalone generation, separate from runtime scene loading.
use super::{
    GenerationPlan, PHASES, TABLE_BYTES_LIMIT, COEFFICIENT_BYTES_LIMIT, Tables, Rounding, invalid,
    write_table,
};
use crate::rayleigh::{decode_binary, decode_png};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const RECIPE_LIMIT: usize = 64 * 1024;
type Key = [u64; 2];

fn key(file: &File) -> io::Result<Key> {
    let identity = xplanet_receipt_fs::identity(file)?;
    Ok([identity[0], identity[1]])
}

fn real_directory(path: &Path) -> io::Result<Key> {
    if path.canonicalize()? != path {
        return Err(invalid("scattering directories must not traverse symlinks"));
    }
    key(&xplanet_receipt_fs::open_directory(path)?)
}

fn portable_component(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !part.is_empty()
        && !matches!(part, "." | "..")
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
        })
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|s| matches!(s, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
        }))
}

fn project_path(root: &Path, relative: &str) -> io::Result<PathBuf> {
    if !relative.split('/').all(portable_component) {
        return Err(invalid(
            "scattering paths must be portable project-relative paths",
        ));
    }
    Ok(root.join(relative))
}

fn capture_recipe(path: &Path) -> io::Result<(Vec<u8>, [u64; 8])> {
    if path.canonicalize()? != path {
        return Err(invalid(
            "scattering recipe must be a real project file, without symlinks",
        ));
    }
    let mut f = xplanet_receipt_fs::open(path)?;
    let before = xplanet_receipt_fs::identity(&f)?;
    let size = f.metadata()?.len();
    if size > RECIPE_LIMIT as u64 {
        return Err(invalid("scattering recipe exceeds 64 KiB"));
    }
    let mut bytes = Vec::new();
    (&mut f)
        .take(RECIPE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size
        || before != xplanet_receipt_fs::identity(&f)?
        || path.canonicalize()? != path
        || before != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(path)?)?
    {
        return Err(invalid("scattering recipe changed while reading"));
    }
    Ok((bytes, before))
}

fn strict_recipe(path: &Path, bytes: &[u8]) -> io::Result<Tables> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| invalid("scattering recipe must be UTF-8"))?;
    let t = Tables::parse(path, text)?;
    let mut fields = text
        .lines()
        .flat_map(|line| line.split('#').next().unwrap_or("").split_whitespace())
        .skip(9 + t.incidence.len() + t.emission.len() + t.tangent.len());
    let mut seen = BTreeSet::new();
    let positive = |raw: Option<&str>| -> io::Result<f64> {
        raw.and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| invalid("generation parameters must be finite and positive"))
    };
    while let Some(field) = fields.next() {
        if !seen.insert(field) {
            return Err(invalid("duplicate scattering generation parameter"));
        }
        match field {
            "WAVELENGTHS" => {
                if fields.next() != Some("3") {
                    return Err(invalid("scattering generation requires three wavelengths"));
                }
                for _ in 0..3 {
                    positive(fields.next())?;
                }
            }
            "RADIUS" | "SCALE_HEIGHT" | "INDEX_OF_REFRACTION" | "DENSITY" => {
                positive(fields.next())?;
            }
            _ => return Err(invalid("unknown scattering generation parameter")),
        }
    }
    if seen.len() != 5 {
        return Err(invalid("missing scattering generation parameters"));
    }
    Ok(t)
}

fn check_names(tables: &Tables, recipe_name: &str) -> io::Result<()> {
    let mut names = BTreeSet::new();
    names.insert(recipe_name.to_lowercase());
    for template in [&tables.disk, &tables.limb] {
        for phase in 0..PHASES as i32 {
            let name = template.name(phase);
            if !name.is_ascii() || !portable_component(&name) || !names.insert(name.to_lowercase())
            {
                return Err(invalid("unsafe or colliding scattering output filename"));
            }
        }
    }
    Ok(())
}

struct Stage {
    path: PathBuf,
    parent: Key,
    directory: Key,
    files: Vec<(PathBuf, Key, Option<[u64; 8]>)>,
    published: bool,
}
impl Stage {
    fn new(parent: &Path) -> io::Result<Self> {
        let parent_key = real_directory(parent)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        for i in 0..128 {
            let path = parent.join(format!(
                ".xplanet-scattering-{}-{stamp:x}-{i}",
                std::process::id()
            ));
            match builder.create(&path) {
                Ok(()) => {
                    let directory = real_directory(&path)?;
                    return Ok(Self {
                        path,
                        parent: parent_key,
                        directory,
                        files: Vec::new(),
                        published: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(invalid(
            "unable to create a new scattering staging directory",
        ))
    }
    fn check(&self) -> io::Result<()> {
        if real_directory(self.path.parent().unwrap())? != self.parent
            || real_directory(&self.path)? != self.directory
        {
            return Err(invalid("scattering staging directory changed"));
        }
        Ok(())
    }
    fn create(&mut self, name: &str) -> io::Result<(PathBuf, File)> {
        self.check()?;
        let path = self.path.join(name);
        let file = File::create_new(&path)?;
        let id = key(&file)?;
        self.files.push((path.clone(), id, None));
        Ok((path, file))
    }
    fn seal(&mut self, file: &File, path: &Path) -> io::Result<()> {
        self.check()?;
        let stamp = xplanet_receipt_fs::identity(file)?;
        if xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(path)?)? != stamp {
            return Err(invalid("staged scattering output changed during encoding"));
        }
        let entry = self.files.last_mut().expect("a created output file");
        if entry.0 != path || entry.1 != [stamp[0], stamp[1]] {
            return Err(invalid("staged scattering output was replaced"));
        }
        entry.2 = Some(stamp);
        Ok(())
    }
    fn readback(&self, path: &Path) -> io::Result<File> {
        self.check()?;
        let file = xplanet_receipt_fs::open(path)?;
        let entry = self.files.last().expect("a sealed output file");
        if entry.0 != path || Some(xplanet_receipt_fs::identity(&file)?) != entry.2 {
            return Err(invalid("staged scattering output changed before decoding"));
        }
        Ok(file)
    }
    fn publish(mut self, to: &Path) -> io::Result<()> {
        self.check()?;
        for (path, _, stamp) in &self.files {
            if Some(xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(
                path,
            )?)?)
                != *stamp
            {
                return Err(invalid(
                    "staged scattering output changed before publication",
                ));
            }
        }
        if fs::read_dir(&self.path)?.count() != self.files.len() {
            return Err(invalid("unexpected staged scattering output"));
        }
        xplanet_receipt_fs::publish_new_directory(&self.path, to)?;
        self.published = true;
        Ok(())
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.published || self.check().is_err() {
            return;
        }
        // Never recursively delete a path which may now contain another
        // process's files. Remove only tracked, identity-matched outputs.
        for (path, id, _) in &self.files {
            if self.check().is_err() {
                return;
            }
            if xplanet_receipt_fs::open(path)
                .and_then(|f| key(&f))
                .is_ok_and(|actual| actual == *id)
            {
                let _ = fs::remove_file(path);
            }
        }
        if self.check().is_ok() {
            let _ = fs::remove_dir(&self.path);
        }
    }
}

fn report(
    plan: GenerationPlan,
    recipe: &[u8],
    actual: Option<u64>,
    out: impl Write,
) -> io::Result<()> {
    let mut out = out;
    serde_json::to_writer(
        &mut out,
        &serde_json::json!({
            "schema_version":1,
            "plan":plan,
            "recipe_sha256":format!("{:x}",Sha256::digest(recipe)),
            "recipe_bytes":recipe.len(),
            "total_files":plan.tables+1,
            "total_bytes_upper_bound":plan.encoded_table_bytes_upper_bound+recipe.len() as u64,
            "total_bytes":actual,
        }),
    )?;
    writeln!(out)
}

/// Bounded offline Rayleigh table preflight or generation. No scene or
/// rendering operation invokes this command implicitly.
pub fn run_generation_command(args: &[String], out: impl Write) -> io::Result<()> {
    let (recipe,root,output) = match args {
        [recipe,flag,root,check] if flag=="--project-root" && check=="--check" => (recipe,root,None),
        [recipe,flag,root,outflag,dest] if flag=="--project-root" && outflag=="--output-dir" => (recipe,root,Some(dest)),
        _ => return Err(invalid("expected --generate-scattering-tables RECIPE --project-root ROOT (--check | --output-dir NEW_DIR)")),
    };
    let root = Path::new(root).canonicalize()?;
    real_directory(&root)?;
    let input = project_path(&root, recipe)?;
    let (bytes, identity) = capture_recipe(&input)?;
    let name = input
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid("invalid scattering recipe name"))?;
    let tables = strict_recipe(&input, &bytes)?;
    check_names(&tables, name)?;
    let plan = tables.generation_plan(Rounding::Shipping)?;
    if plan.encoded_table_bytes_upper_bound + bytes.len() as u64 > COEFFICIENT_BYTES_LIMIT {
        return Err(invalid(
            "scattering output set exceeds 256 MiB including recipe",
        ));
    }
    let Some(output) = output else {
        return report(plan, &bytes, None, out);
    };
    let dest = project_path(&root, output)?;
    let parent = dest
        .parent()
        .ok_or_else(|| invalid("missing output parent"))?;
    real_directory(parent)?;
    match fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "scattering output directory already exists",
            ))
        }
    }
    let mut stage = Stage::new(parent)?;
    let mut actual = bytes.len() as u64;
    let (recipe_path, mut recipe_file) = stage.create(name)?;
    recipe_file.write_all(&bytes)?;
    recipe_file.sync_all()?;
    stage.seal(&recipe_file, &recipe_path)?;
    drop(recipe_file);
    tables.generate_each(
        Rounding::Shipping,
        |template, width, height, phase, values| {
            if template.png && values.iter().any(|v| *v > 1.0) {
                return Err(invalid(
                    "PNG Rayleigh coefficients must fit the original 0..1 representation",
                ));
            }
            let (path, mut file) = stage.create(&template.name(phase))?;
            write_table(&mut file, template, width, height, values)?;
            file.sync_all()?;
            let length = file.metadata()?.len();
            stage.seal(&file, &path)?;
            drop(file);
            if length > TABLE_BYTES_LIMIT
                || actual + length > COEFFICIENT_BYTES_LIMIT
                || (!template.png
                    && length != 3 * std::mem::size_of::<usize>() as u64 + 8 * values.len() as u64)
            {
                return Err(invalid(
                    "generated scattering output exceeds its declared size",
                ));
            }
            let readback = stage.readback(&path)?;
            let decoded = if template.png {
                decode_png(io::BufReader::new(readback), width, height)?
            } else {
                decode_binary(readback, width, height)?
            };
            if decoded.len() != values.len()
                || !decoded.iter().zip(values).all(|(value, expected)| {
                    let expected = if template.png {
                        f64::from((expected * f64::from(u32::MAX)) as u32) / f64::from(u32::MAX)
                    } else {
                        *expected
                    };
                    value.to_bits() == expected.to_bits()
                })
            {
                return Err(invalid(
                    "generated scattering table failed decoded coefficient verification",
                ));
            }
            actual += length;
            Ok(())
        },
    )?;
    if stage.files.len() as u64 != plan.tables + 1
        || actual > plan.encoded_table_bytes_upper_bound + bytes.len() as u64
        || capture_recipe(&input)? != (bytes.clone(), identity)
    {
        return Err(invalid(
            "scattering source or staged output changed during generation",
        ));
    }
    stage.publish(&dest)?;
    report(plan, &bytes, Some(actual), out)
}
