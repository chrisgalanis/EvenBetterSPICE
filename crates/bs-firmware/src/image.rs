//! From the files a build leaves to the chip's flash contents.
use crate::esp::FLASH_BYTES;

const APP_AT: usize = 0x10000;
const TABLE_AT: usize = 0x8000;
const IMAGE_MAGIC: u8 = 0xE9;
const TABLE_MAGIC: [u8; 2] = [0xAA, 0x50];
const APP_PARTITION: u8 = 0;

/// `esp_chip_id_t` of the image header.
fn chip_name(id: u16) -> &'static str {
    match id {
        0x0000 => "ESP32",
        0x0002 => "ESP32-S2",
        0x0005 => "ESP32-C3",
        0x0009 => "ESP32-S3",
        0x000C => "ESP32-C2",
        0x000D => "ESP32-C6",
        0x0010 => "ESP32-H2",
        0x0012 => "ESP32-P4",
        0x0017 => "ESP32-C5",
        _ => "another chip",
    }
}

fn check_chip(image: &[u8]) -> Result<(), String> {
    if image.len() < 24 || image[0] != IMAGE_MAGIC {
        return Err("This is not an ESP32 firmware file. Choose the .bin file your build made (not the .elf or .hex).".into());
    }
    let id = u16::from_le_bytes([image[12], image[13]]);
    if id == 9 {
        return Ok(());
    }
    Err(format!("This firmware was built for the {}, and the board has an ESP32-S3. Build it for the XIAO ESP32-S3.", chip_name(id)))
}

/// A whole flash image (bootloader, partition table and app in one file) has the table at its usual place.
fn is_merged(file: &[u8]) -> bool {
    file.len() > APP_AT && file[TABLE_AT..TABLE_AT + 2] == TABLE_MAGIC
}

/// Where the app goes: the first app partition of the table.
fn app_offset(table: &[u8]) -> usize {
    table
        .as_chunks::<32>()
        .0
        .iter()
        .take_while(|e| e[..2] == TABLE_MAGIC)
        .filter(|e| e[2] == APP_PARTITION)
        .map(|e| u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize)
        .min()
        .unwrap_or(APP_AT)
}

/// The flash pieces (offset, bytes) of a firmware file. `bootloader` and `table` are the files the build left next to an
/// app-only `file`. Without them the ones of the Arduino core for the XIAO ESP32-S3 Plus are used.
pub fn pieces(file: &[u8], bootloader: Option<Vec<u8>>, table: Option<Vec<u8>>) -> Result<Vec<(usize, Vec<u8>)>, String> {
    check_chip(file)?;
    if file.len() > FLASH_BYTES {
        return Err(format!("The firmware file is {} MB, and the board has {} MB of flash.", file.len() >> 20, FLASH_BYTES >> 20));
    }
    if is_merged(file) {
        return Ok(vec![(0, file.to_vec())]);
    }
    let boot = bootloader.filter(|b| check_chip(b).is_ok()).unwrap_or_else(|| crate::unpack(include_bytes!("../rom/esp32s3_bootloader.bin.gz")));
    let table = table.filter(|t| t.starts_with(&TABLE_MAGIC)).unwrap_or_else(|| crate::unpack(include_bytes!("../rom/default_partitions.bin.gz")));
    let at = app_offset(&table);
    if at + file.len() > FLASH_BYTES {
        return Err("The app does not fit in the board's flash at the place its partition table gives.".into());
    }
    Ok(vec![(0, boot), (TABLE_AT, table), (at, file.to_vec())])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(chip: u16) -> Vec<u8> {
        let mut v = vec![0u8; 64];
        v[0] = IMAGE_MAGIC;
        v[12..14].copy_from_slice(&chip.to_le_bytes());
        v
    }

    #[test]
    fn an_app_gets_a_bootloader_and_a_table() {
        let p = pieces(&image(9), None, None).unwrap();
        assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), [0, TABLE_AT, APP_AT]);
    }

    #[test]
    fn a_merged_file_is_used_as_it_is() {
        let mut f = image(9);
        f.resize(APP_AT + 100, 0xff);
        f[TABLE_AT..TABLE_AT + 2].copy_from_slice(&TABLE_MAGIC);
        assert_eq!(pieces(&f, None, None).unwrap(), [(0, f)]);
    }

    #[test]
    fn wrong_files_are_refused_in_plain_words() {
        assert!(pieces(b"\x7fELF", None, None).unwrap_err().contains("not an ESP32 firmware file"));
        assert!(pieces(&image(5), None, None).unwrap_err().contains("ESP32-C3"));
    }
}
