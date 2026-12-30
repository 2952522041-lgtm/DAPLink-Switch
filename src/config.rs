//! Work with slices of the original bytes. Comments do not need to be UTF-8.
use anyhow::{bail, ensure, Context, Result};

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    pub mode: String,
    pub address: String,
    pub rate: String,
    offset: usize,
    mode_range: std::ops::Range<usize>,
    rate_range: Option<std::ops::Range<usize>>,
}

#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub mode: &'a str,
    pub address: &'a str,
    pub rate: Option<&'a str>,
}

impl Target<'_> {
    pub fn matches(self, mode: &str, address: &str, rate: &str) -> bool {
        self.mode == mode && self.address == address && self.rate.is_none_or(|r| r == rate)
    }
}

fn known_mode(mode: &str) -> bool {
    matches!(mode, "master" | "slave" | "usb")
}

pub const RATES: [&str; 4] = ["2M", "1M", "500K", "125K"];

pub fn known_rate(s: &str) -> bool {
    RATES.contains(&s)
}

impl Config {
    // Offsets refer to the original bytes, including non-UTF-8 comments.
    pub fn patched(&self, raw: &[u8], target: Target<'_>) -> Result<Vec<u8>> {
        ensure!(known_mode(target.mode), "未知的目标模式。");
        let address = address(target.address)?;
        let mut out = raw.to_vec();
        if address != self.address {
            out[self.offset..self.offset + 8].copy_from_slice(address.as_bytes());
        }
        // Both mode and rate can change length, and either section can come first.
        let mut edits = Vec::new();
        if target.mode != self.mode {
            edits.push((self.mode_range.clone(), target.mode));
        }
        if let Some(rate) = target.rate {
            ensure!(
                known_rate(rate) && known_rate(&self.rate),
                "设备速率缺失或未知，只能使用 rate 为 keep 的 profile。"
            );
            let range = self.rate_range.clone().context("缺少速率字段。")?;
            edits.push((range, rate));
        }
        edits.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, value) in edits {
            out.splice(range, value.bytes());
        }
        ensure!(out.len() <= 4096, "修改后的配置超过 4096 字节。");
        Ok(out)
    }
}

pub fn address(s: &str) -> Result<String> {
    ensure!(
        s.len() == 8 && s.bytes().all(|x| x.is_ascii_hexdigit()),
        "地址必须是 8 位十六进制数。"
    );
    Ok(s.to_ascii_lowercase())
}

pub fn serial_ok(s: &str) -> bool {
    (8..=32).contains(&s.len()) && s.bytes().all(|x| x.is_ascii_hexdigit())
}

pub fn marker(data: &[u8]) -> bool {
    let prefix = b"Horco CMSIS-DAP V208";
    data.get(..prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        && data
            .get(prefix.len())
            .is_none_or(|v| v.is_ascii_whitespace() || *v == 0)
}

pub fn parse(raw: &[u8]) -> Result<Config> {
    ensure!(
        (1..=4096).contains(&raw.len()) && !raw.contains(&0),
        "CONF.TXT 长度或编码异常。"
    );
    let mut c = Config::default();
    let mut section: &[u8] = b"";
    let mut base_seen = false;
    let mut advance_seen = false;
    let text = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    for line in text.split(|b| matches!(*b, b'\n' | b'\r')) {
        let item = line
            .split(|b| matches!(*b, b';' | b'#'))
            .next()
            .unwrap()
            .trim_ascii();
        if item.is_empty() {
            continue;
        }
        if item[0] == b'[' {
            let value = item[1..]
                .strip_suffix(b"]")
                .context("配置分区格式异常。")?
                .trim_ascii();
            ensure!(
                !value.is_empty() && !value.contains(&b'[') && !value.contains(&b']'),
                "配置分区格式异常。"
            );
            section = value;
            if section.eq_ignore_ascii_case(b"base") {
                ensure!(!base_seen, "配置中有重复的 [base]。");
                base_seen = true;
            } else if section.eq_ignore_ascii_case(b"advance") {
                ensure!(!advance_seen, "配置中有重复的 [advance]。");
                advance_seen = true;
            }
            continue;
        }
        let mut parts = item.splitn(2, |b| *b == b'=');
        let key = parts.next().unwrap().trim_ascii();
        let value = parts.next();
        let val = value.unwrap_or_default().trim_ascii();
        if section.eq_ignore_ascii_case(b"advance") {
            if key.eq_ignore_ascii_case(b"rate") {
                ensure!(c.rate_range.is_none(), "rate 重复。");
                ensure!(value.is_some(), "rate 格式异常。");
                let start = val.as_ptr() as usize - raw.as_ptr() as usize;
                c.rate_range = Some(start..start + val.len());
                if val.len() <= 12 && val.iter().all(u8::is_ascii_alphanumeric) {
                    c.rate = String::from_utf8_lossy(val).into_owned();
                }
            } else if key.len() > 4
                && key[..4].eq_ignore_ascii_case(b"rate")
                && !key[4].is_ascii_alphanumeric()
                && key[4] != b'_'
            {
                bail!("rate 格式异常。");
            }
        }
        if !section.eq_ignore_ascii_case(b"base") {
            continue;
        }
        if key.eq_ignore_ascii_case(b"mode") {
            ensure!(c.mode.is_empty() && !val.is_empty(), "mode 缺失或重复。");
            c.mode = std::str::from_utf8(val)?.to_ascii_lowercase();
            let start = val.as_ptr() as usize - raw.as_ptr() as usize;
            c.mode_range = start..start + val.len();
        } else if key.eq_ignore_ascii_case(b"addr") {
            ensure!(c.address.is_empty(), "addr 重复。");
            c.address = address(std::str::from_utf8(val)?)?;
            // val is a nonempty subslice of raw, including for CR-only and BOM files.
            c.offset = val.as_ptr() as usize - raw.as_ptr() as usize;
        } else if key.len() > 4
            && (key[..4].eq_ignore_ascii_case(b"addr") || key[..4].eq_ignore_ascii_case(b"mode"))
            && !key[4].is_ascii_alphanumeric()
            && key[4] != b'_'
        {
            bail!("mode 或 addr 格式异常。");
        }
    }
    ensure!(
        !c.address.is_empty() && known_mode(&c.mode),
        "请核对 [base] 下的 mode 和 addr。"
    );
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_physical_instance() {
        for id in [
            r"USB\VID_FAED&PID_4874&MI_00\AABBCCDD",
            r"USBSTOR\VID_FAED&PID_4874\AABBCCDD",
            r"USB\VID_FAED&PID_4872\AABBCCDD",
            r"USB\VID_FAED&PID_4873\*",
            r"USB\VID_FAED&PID_4874\AABBCCDD EXTRA",
            r"USB\ROOT_HUB30\AABBCCDD",
        ] {
            assert!(crate::usb::Usb::windows(id, "").is_none());
        }
        for pid in ["4873", "4874"] {
            let id = format!(r"usb\vid_faed&pid_{pid}\aabbccdd");
            assert_eq!(
                crate::usb::Usb::windows(&id, "")
                    .map(|u| u.serial)
                    .as_deref(),
                Some("AABBCCDD")
            );
        }
    }

    #[test]
    fn preserve_offsets_and_non_utf8() {
        let mut data = b"\xef\xbb\xbf# \xff 11223344\r\n[ Base ] ; x\n  mode = MASTER\r ADDR = 11223344  # abc\r[advance]\r\naddr=ffffffff\nrate=2M\nesp_down=enable".to_vec();
        let c = parse(&data).unwrap();
        assert_eq!(c.rate, "2M");
        assert_eq!(c.mode, "master");
        data[c.offset..c.offset + 8].copy_from_slice(b"01234567");
        assert_eq!(data,b"\xef\xbb\xbf# \xff 11223344\r\n[ Base ] ; x\n  mode = MASTER\r ADDR = 01234567  # abc\r[advance]\r\naddr=ffffffff\nrate=2M\nesp_down=enable");
    }
    #[test]
    fn patch_different_lengths_without_touching_other_bytes() -> Result<()> {
        let original = b"\xef\xbb\xbf[advance]\r\nRate = 2M   ; \xff\r\nesp_down=enable\r\n[base]\naddr=ABCD1234\nMode = usb  # \xfe\n";
        let target = Target {
            mode: "master",
            address: "abcd1234",
            rate: Some("125K"),
        };
        let long = parse(original)?.patched(original, target)?;
        assert_eq!(long,b"\xef\xbb\xbf[advance]\r\nRate = 125K   ; \xff\r\nesp_down=enable\r\n[base]\naddr=ABCD1234\nMode = master  # \xfe\n");
        let undo = Target {
            mode: "usb",
            rate: Some("2M"),
            ..target
        };
        assert_eq!(parse(&long)?.patched(&long, undo)?, original);
        let raw = b"[base]\rmode=slave\raddr=aabbccdd\r[advance]\rrate=2M";
        assert_eq!(
            parse(raw)?.patched(raw, target)?,
            b"[base]\rmode=master\raddr=abcd1234\r[advance]\rrate=125K"
        );
        let base = "[base]\naddr=abcdef00\nmode=master\n[advance]\n";
        for suffix in ["", "rate=", "rate=weird", "rate=2 m"] {
            let raw = format!("{base}{suffix}");
            let cfg = parse(raw.as_bytes())?;
            assert!(cfg.patched(raw.as_bytes(), target).is_err());
            assert_eq!(
                cfg.patched(
                    raw.as_bytes(),
                    Target {
                        rate: None,
                        ..target
                    }
                )?,
                raw.replace("abcdef00", "abcd1234").as_bytes()
            );
        }
        for suffix in ["rate=2M\nRATE=1M", "rate=\nrate=1M", "[advance]", "rate:2M"] {
            assert!(parse(format!("{base}{suffix}").as_bytes()).is_err());
        }
        Ok(())
    }

    #[test]
    fn ambiguous_config_is_rejected() {
        let ok = "[base]\nmode=master\naddr=0000FFFF\n";
        for bad in [
            "mode=master",
            "addr=88888888",
            "[BaSe]",
            "[test",
            "addr:bad",
            "mode",
            "[x]]",
            "\0",
        ] {
            assert!(parse(format!("{ok}{bad}").as_bytes()).is_err(), "{bad}");
        }
        for bad in [
            "",
            "addr=00000000",
            "addr=00x00000",
            "addr=000000000",
            "addr = ",
            "mode=usbx\naddr=12345678",
        ] {
            assert!(parse(format!("[base]\n{bad}").as_bytes()).is_err());
        }
        assert!(parse(&vec![b'a'; 4097]).is_err());
        assert!(parse(b"[base]\naddr=12345678\nmode=slave\n").is_ok());
        assert_eq!(parse(ok.as_bytes()).unwrap().address, "0000ffff");
    }
    #[test]
    fn validate_identity() {
        assert!(serial_ok("aAbbCCdD"));
        for bad in [
            "",
            "000",
            "1234567*",
            "12345678\n",
            "12345678\\",
            "111111111111111111111111111111111",
        ] {
            assert!(!serial_ok(bad));
        }
        assert!(!marker(b"Horco CMSIS-DAP V208x"));
        assert!(marker(b"Horco CMSIS-DAP V208\r\ninfo"));
    }
}
