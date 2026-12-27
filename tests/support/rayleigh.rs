use std::{fs, io, path::Path};

pub fn binary_phase(value: f64) -> Vec<u8> {
    let mut bytes = vec![];
    for dim in [3usize, 3, 3] {
        bytes.extend(dim.to_ne_bytes());
    }
    for i in 0..27 {
        bytes.extend((value + f64::from(i / 9) * 0.07).to_ne_bytes());
    }
    bytes
}

pub fn fixture(root: &Path) -> io::Result<()> {
    let folder = root.join("scattering");
    fs::create_dir(&folder)?;
    fs::write(folder.join("earth.recipe"),
        "INCIDENCE 3\n0 90 180\nEMISSION 3\n0 45 90\nTANGENT_HEIGHT 3\n0 1000 2000\nTEMPLATES disk%03d.bin limb%03d.bin\nWAVELENGTHS 3\n700 510 440\nRADIUS 6378.140\nSCALE_HEIGHT 1000000\nINDEX_OF_REFRACTION 1.000293\nDENSITY 2.6867774e25\n")?;
    for phase in 0..=180 {
        for family in ["disk", "limb"] {
            fs::write(
                folder.join(format!("{family}{phase:03}.bin")),
                binary_phase(0.13 + f64::from(phase) / 1000.0),
            )?;
        }
    }
    Ok(())
}
