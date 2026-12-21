use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

pub const FOOTER_MAGIC: &[u8; 8] = b"RLPAY001";
pub const FOOTER_LEN: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayloadInfo {
    pub payload_offset: u64,
    pub payload_len: u64,
    pub sha256: [u8; 32],
}

pub fn encode_footer(payload_len: u64, sha256: [u8; 32]) -> [u8; FOOTER_LEN] {
    let mut footer = [0u8; FOOTER_LEN];
    footer[..8].copy_from_slice(&payload_len.to_le_bytes());
    footer[8..40].copy_from_slice(&sha256);
    footer[40..48].copy_from_slice(FOOTER_MAGIC);
    footer
}

pub fn decode_footer_at(footer_offset: u64, footer: &[u8]) -> Result<PayloadInfo> {
    if footer.len() != FOOTER_LEN {
        bail!("некорректная длина футера установщика");
    }
    if &footer[40..48] != FOOTER_MAGIC {
        bail!("в файле нет данных установщика RustLoad");
    }
    let payload_len = u64::from_le_bytes(footer[..8].try_into().expect("8 bytes"));
    let mut sha256 = [0u8; 32];
    sha256.copy_from_slice(&footer[8..40]);
    let payload_offset = footer_offset
        .checked_sub(payload_len)
        .context("длина payload больше размера файла")?;
    Ok(PayloadInfo {
        payload_offset,
        payload_len,
        sha256,
    })
}

pub fn decode_footer(file_len: u64, footer: &[u8]) -> Result<PayloadInfo> {
    let footer_offset = file_len
        .checked_sub(FOOTER_LEN as u64)
        .context("файл короче футера установщика")?;
    decode_footer_at(footer_offset, footer)
}

fn copy_stream<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    mut hasher: Option<&mut Sha256>,
) -> Result<u64> {
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer).context("ошибка чтения")?;
        if read == 0 {
            break;
        }
        if let Some(hasher) = hasher.as_deref_mut() {
            hasher.update(&buffer[..read]);
        }
        writer.write_all(&buffer[..read]).context("ошибка записи")?;
        total += read as u64;
    }
    Ok(total)
}

pub fn pack_files(stub: &Path, payload: &Path, out: &Path) -> Result<()> {
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("не удалось создать {}", parent.display()))?;
    }
    let mut stub_reader = BufReader::new(
        File::open(stub).with_context(|| format!("не удалось открыть {}", stub.display()))?,
    );
    let mut payload_reader = BufReader::new(
        File::open(payload).with_context(|| format!("не удалось открыть {}", payload.display()))?,
    );
    let out_file =
        File::create(out).with_context(|| format!("не удалось создать {}", out.display()))?;
    let mut writer = BufWriter::new(out_file);

    copy_stream(&mut stub_reader, &mut writer, None)?;
    let mut hasher = Sha256::new();
    let payload_len = copy_stream(&mut payload_reader, &mut writer, Some(&mut hasher))?;
    let digest: [u8; 32] = hasher.finalize().into();
    writer.write_all(&encode_footer(payload_len, digest))?;
    writer.flush()?;
    Ok(())
}

pub fn read_embedded_payload(exe: &Path) -> Result<Vec<u8>> {
    let data = fs::read(exe).with_context(|| format!("не удалось открыть {}", exe.display()))?;
    if data.len() < FOOTER_LEN {
        bail!("в файле нет данных установщика RustLoad");
    }
    // Authenticode appends its certificate after our footer, so the footer
    // is found from the end instead of requiring it to be the last 48 bytes.
    let footer_start = data
        .windows(FOOTER_LEN)
        .rposition(|window| &window[40..48] == FOOTER_MAGIC)
        .context("в файле нет данных установщика RustLoad")?;
    let info = decode_footer_at(
        footer_start as u64,
        &data[footer_start..footer_start + FOOTER_LEN],
    )?;
    let len = usize::try_from(info.payload_len).context("payload слишком большой")?;
    let start = usize::try_from(info.payload_offset).context("payload слишком большой")?;
    let end = start
        .checked_add(len)
        .filter(|end| *end <= footer_start)
        .context("длина payload больше размера файла")?;
    let payload = &data[start..end];
    let digest: [u8; 32] = Sha256::digest(payload).into();
    if digest != info.sha256 {
        bail!("контрольная сумма установочного файла не совпадает");
    }
    Ok(payload.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, write_file};
    use std::fs;

    #[test]
    fn pack_and_read_payload_roundtrip() {
        let tmp = TempDir::new("payload");
        let stub = tmp.join("stub.exe");
        let app = tmp.join("app.exe");
        let out = tmp.join("setup.exe");
        write_file(&stub, b"STUB");
        write_file(&app, b"hello payload");

        pack_files(&stub, &app, &out).unwrap();
        assert_eq!(fs::read(&out).unwrap().len(), 4 + 13 + 48);
        assert_eq!(read_embedded_payload(&out).unwrap(), b"hello payload");
    }

    #[test]
    fn reads_payload_with_trailing_authenticode_signature() {
        let tmp = TempDir::new("payload-signed");
        let stub = tmp.join("stub.exe");
        let app = tmp.join("app.exe");
        let out = tmp.join("setup.exe");
        write_file(&stub, b"STUB");
        write_file(&app, b"signed payload");
        pack_files(&stub, &app, &out).unwrap();
        let mut bytes = fs::read(&out).unwrap();
        bytes.extend_from_slice(&[0xAB; 4096]);
        fs::write(&out, bytes).unwrap();
        assert_eq!(
            read_embedded_payload(&out).unwrap(),
            b"signed payload".to_vec()
        );
    }

    #[test]
    fn tampered_payload_fails_checksum() {
        let tmp = TempDir::new("payload-tamper");
        let stub = tmp.join("stub.exe");
        let app = tmp.join("app.exe");
        let out = tmp.join("setup.exe");
        write_file(&stub, b"STUB");
        write_file(&app, b"hello payload");
        pack_files(&stub, &app, &out).unwrap();

        let mut bytes = fs::read(&out).unwrap();
        bytes[6] ^= 0xff;
        fs::write(&out, bytes).unwrap();
        let err = read_embedded_payload(&out).unwrap_err().to_string();
        assert!(err.to_lowercase().contains("контрольн"), "{err}");
    }

    #[test]
    fn rejects_missing_magic_short_footer_and_bad_length() {
        let tmp = TempDir::new("payload-bad");
        let no_magic = tmp.join("no-magic.exe");
        write_file(&no_magic, &[0u8; 60]);
        assert!(read_embedded_payload(&no_magic).is_err());

        let short = tmp.join("short.exe");
        write_file(&short, &[1u8; 10]);
        assert!(read_embedded_payload(&short).is_err());

        let footer = encode_footer(1_000_000, [0u8; 32]);
        assert!(decode_footer(100, &footer).is_err());

        let mut wrong_magic = footer;
        wrong_magic[47] = b'X';
        assert!(decode_footer(100, &wrong_magic).is_err());
    }
}
