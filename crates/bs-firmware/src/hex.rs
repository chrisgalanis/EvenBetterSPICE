//! Reads the flash image a build made: Intel HEX or the bytes themselves.

/// What goes into a flash of `size` bytes that the file addresses from `base`. The rest is erased (0xff).
pub(crate) fn flash(file: &[u8], base: u32, size: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0xff; size];
    let full = |end: usize| format!("This firmware needs {end} bytes of flash and the chip has {size}.");
    if file.starts_with(b"\x7fELF") {
        return Err("This is an .elf file. Choose the .hex or .bin file of the same build.".into());
    }
    if file.first() != Some(&b':') {
        if file.is_empty() {
            return Err("The file is empty.".into());
        }
        out.get_mut(..file.len()).ok_or_else(|| full(file.len()))?.copy_from_slice(file);
        return Ok(out);
    }
    let mut upper = 0u32;
    for (n, line) in file.split(|&b| b == b'\n').enumerate() {
        let bad = || format!("Line {} of the .hex file is damaged.", n + 1);
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let digits = line.strip_prefix(b":").filter(|d| d.len() % 2 == 0).ok_or_else(bad)?;
        let nibble = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        let r = digits.chunks(2).map(|p| Some(nibble(p[0])? << 4 | nibble(p[1])?)).collect::<Option<Vec<u8>>>().ok_or_else(bad)?;
        if r.len() < 5 || r.len() != usize::from(r[0]) + 5 || r.iter().fold(0u8, |a, &b| a.wrapping_add(b)) != 0 {
            return Err(bad());
        }
        let (at, data) = (u32::from(r[1]) << 8 | u32::from(r[2]), &r[4..r.len() - 1]);
        match (r[3], data) {
            (0, _) => {
                let start = upper.wrapping_add(at).checked_sub(base).ok_or_else(|| "This firmware is for another microcontroller.".to_string())? as usize;
                let end = start.saturating_add(data.len());
                out.get_mut(start..end).ok_or_else(|| full(end))?.copy_from_slice(data);
            }
            (1, _) => return Ok(out),
            (2, &[a, b]) => upper = (u32::from(a) << 8 | u32::from(b)) << 4,
            (4, &[a, b]) => upper = (u32::from(a) << 8 | u32::from(b)) << 16,
            (3 | 5, _) => {}
            _ => return Err(bad()),
        }
    }
    Err("The .hex file stops before its end.".into())
}

#[cfg(test)]
mod tests {
    use super::flash;

    #[test]
    fn reads_records_and_refuses_damage() {
        let f = flash(b":020000040800F2\r\n:0400040001020304EE\r\n:00000001FF\r\n", 0x0800_0000, 16).unwrap();
        assert_eq!(&f[..9], [0xff, 0xff, 0xff, 0xff, 1, 2, 3, 4, 0xff]);
        assert!(flash(b":0400040001020304EF\n:00000001FF\n", 0, 16).unwrap_err().contains("Line 1"));
        assert!(flash(b":0400040001020304EE\n", 0, 16).unwrap_err().contains("before its end"));
        assert!(flash(&[1; 20], 0, 16).unwrap_err().contains("20 bytes"));
    }
}
