//! Direct Raspberry Pi VideoCore mailbox communication over `/dev/vcio` (or `/dev/vcio_gencmd`).
//!
//! Replaces all `vcgencmd` subprocess invocations with zero-fork `ioctl` calls
//! matching `raspberrypi/utils/vcgencmd/vcgencmd.c`.

use crate::model::BackendError;
use crate::parsers::{parse_clock_hz, parse_temp_vc};

pub const MBOX_REQUEST: u32 = 0x0000_0000;
pub const MBOX_RESPONSE_SUCCESS: u32 = 0x8000_0000;
pub const MBOX_TAG_END: u32 = 0x0000_0000;

pub const MBOX_TAG_GET_TEMPERATURE: u32 = 0x0003_0006;
pub const MBOX_TAG_GET_CLOCK_RATE_MEASURED: u32 = 0x0003_0047;
pub const MBOX_TAG_GET_GENCMD_RESULT: u32 = 0x0003_0080;

pub const MBOX_CLOCK_ARM: u32 = 3;
pub const MBOX_CLOCK_V3D: u32 = 5;

/// Matches `MAX_STRING` in `raspberrypi/utils/vcgencmd/vcgencmd.c`.
pub const MAX_GENCMD_STRING: usize = 4 * 1024;
const GENCMD_HEADER_WORDS: usize = 6; // size, req, tag, buf_len, req_len, error_word
const GENCMD_TOTAL_WORDS: usize = (MAX_GENCMD_STRING / 4) + GENCMD_HEADER_WORDS + 1;

/// Aligned property buffer for `GET_GENCMD_RESULT` (`0x00030080`).
#[repr(C, align(16))]
pub struct GencmdBuffer {
    pub words: [u32; GENCMD_TOTAL_WORDS],
}

impl GencmdBuffer {
    pub fn encode(command: &str) -> Result<Self, BackendError> {
        let cmd_bytes = command.as_bytes();
        if cmd_bytes.len() + 1 >= MAX_GENCMD_STRING {
            return Err(BackendError::InvalidInput(format!(
                "mailbox gencmd command too long ({} bytes)",
                cmd_bytes.len()
            )));
        }

        let mut buf = Self {
            words: [0u32; GENCMD_TOTAL_WORDS],
        };
        buf.words[0] = (GENCMD_TOTAL_WORDS * 4) as u32;
        buf.words[1] = MBOX_REQUEST;
        buf.words[2] = MBOX_TAG_GET_GENCMD_RESULT;
        buf.words[3] = (MAX_GENCMD_STRING + 4) as u32; // error word (4) + string buffer
        buf.words[4] = 0; // request_len
        buf.words[5] = 0; // error response word

        // Copy null-terminated ASCII command into words[6..].
        let mut idx = 0usize;
        while idx < cmd_bytes.len() {
            let mut chunk = [0u8; 4];
            for (j, slot) in chunk.iter_mut().enumerate() {
                if idx + j < cmd_bytes.len() {
                    *slot = cmd_bytes[idx + j];
                }
            }
            buf.words[GENCMD_HEADER_WORDS + (idx / 4)] = u32::from_le_bytes(chunk);
            idx += 4;
        }
        buf.words[GENCMD_TOTAL_WORDS - 1] = MBOX_TAG_END;
        Ok(buf)
    }

    pub fn decode(&self) -> Result<String, BackendError> {
        if self.words[1] != MBOX_RESPONSE_SUCCESS {
            return Err(BackendError::Io(format!(
                "mailbox response status 0x{:08x}",
                self.words[1]
            )));
        }
        let firmware_err = self.words[5];
        if firmware_err != 0 {
            return Err(BackendError::Io(format!(
                "mailbox gencmd firmware error code {firmware_err}"
            )));
        }

        let payload_words = &self.words[GENCMD_HEADER_WORDS..GENCMD_TOTAL_WORDS - 1];
        let mut bytes = Vec::with_capacity(256);
        for &w in payload_words {
            for b in w.to_le_bytes() {
                if b == 0 {
                    return Ok(String::from_utf8_lossy(&bytes).into_owned());
                }
                bytes.push(b);
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Aligned property buffer for 2-word request/response tags (clock rate, temperature).
#[repr(C, align(16))]
pub struct PropertyU32PairBuffer {
    pub words: [u32; 8],
}

impl PropertyU32PairBuffer {
    pub fn encode(tag: u32, id: u32) -> Self {
        Self {
            words: [
                32,           // total buffer size in bytes (8 * 4)
                MBOX_REQUEST, // request code
                tag,          // tag id
                8,            // value buffer size (2 * u32)
                4,            // request length (1 * u32)
                id,           // input id (clock id or temp id)
                0,            // response value
                MBOX_TAG_END, // end tag
            ],
        }
    }

    pub fn decode(&self) -> Result<u32, BackendError> {
        if self.words[1] != MBOX_RESPONSE_SUCCESS {
            return Err(BackendError::Io(format!(
                "mailbox property response status 0x{:08x}",
                self.words[1]
            )));
        }
        Ok(self.words[6])
    }
}

/// Parses `throttled=0x50000` returned by `get_throttled`.
pub fn parse_throttled_response(raw: &str) -> Option<u64> {
    let idx = raw.find("0x")?;
    let rest = &raw[idx + 2..];
    let end = rest
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(rest.len());
    u64::from_str_radix(&rest[..end], 16).ok()
}

/// Direct `/dev/vcio` (or `/dev/vcio_gencmd`) mailbox client.
pub struct VcioClient {
    #[cfg(target_os = "linux")]
    file: std::fs::File,
    gencmd_only: bool,
}

#[cfg(target_os = "linux")]
const IOCTL_MBOX_PROPERTY: libc::c_ulong = {
    // _IOWR(100, 0, char *) = (3 << 30) | (sizeof(char*) << 16) | (100 << 8) | 0
    let ptr_size = std::mem::size_of::<*mut libc::c_char>() as libc::c_ulong;
    (3 << 30) | (ptr_size << 16) | (100 << 8)
};

impl VcioClient {
    /// Opens `/dev/vcio` (using `O_RDONLY` just like `vcgencmd.c`, falling back to `O_RDWR`),
    /// or `/dev/vcio_gencmd` when `/dev/vcio` is restricted.
    #[cfg(target_os = "linux")]
    pub fn open() -> Result<Self, BackendError> {
        use std::fs::OpenOptions;

        let mut last_perm_err = false;
        let mut last_err_msg = String::new();

        for (path, gencmd_only) in [("/dev/vcio", false), ("/dev/vcio_gencmd", true)] {
            match OpenOptions::new().read(true).open(path) {
                Ok(file) => return Ok(Self { file, gencmd_only }),
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        last_perm_err = true;
                    }
                    last_err_msg = format!("cannot open {path}: {e}");
                    // Retry with read+write in case a custom udev setup requires O_RDWR.
                    if let Ok(file) = OpenOptions::new().read(true).write(true).open(path) {
                        return Ok(Self { file, gencmd_only });
                    }
                }
            }
        }

        if last_perm_err {
            Err(BackendError::PermissionDenied(
                "cannot open /dev/vcio (add user to 'video' group or run with sudo)".to_string(),
            ))
        } else {
            Err(BackendError::Io(last_err_msg))
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open() -> Result<Self, BackendError> {
        let _ = self::MBOX_TAG_GET_TEMPERATURE;
        Err(BackendError::Unsupported(
            "/dev/vcio is only available on Raspberry Pi Linux".to_string(),
        ))
    }

    #[cfg(target_os = "linux")]
    fn ioctl_words(&self, words: &mut [u32]) -> Result<(), BackendError> {
        use std::os::unix::io::AsRawFd;
        // SAFETY: `words` is a valid aligned property buffer whose length header matches its slice size.
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                IOCTL_MBOX_PROPERTY as _,
                words.as_mut_ptr(),
            )
        };
        if rc < 0 {
            return Err(BackendError::from_io(
                "ioctl(/dev/vcio, IOCTL_MBOX_PROPERTY)",
                std::io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn ioctl_words(&self, _words: &mut [u32]) -> Result<(), BackendError> {
        Err(BackendError::Unsupported(
            "/dev/vcio is only available on Raspberry Pi Linux".to_string(),
        ))
    }

    pub fn gencmd(&self, command: &str) -> Result<String, BackendError> {
        let mut buf = GencmdBuffer::encode(command)?;
        self.ioctl_words(&mut buf.words)?;
        buf.decode()
    }

    pub fn measured_clock_hz(&self, clock_id: u32, gencmd_name: &str) -> Result<u64, BackendError> {
        if !self.gencmd_only {
            let mut buf = PropertyU32PairBuffer::encode(MBOX_TAG_GET_CLOCK_RATE_MEASURED, clock_id);
            if self.ioctl_words(&mut buf.words).is_ok()
                && let Ok(hz) = buf.decode()
                && hz > 0
            {
                return Ok(hz as u64);
            }
        }
        let raw = self.gencmd(&format!("measure_clock {gencmd_name}"))?;
        parse_clock_hz(&raw)
            .ok_or_else(|| BackendError::Io(format!("unexpected clock response: {raw}")))
    }

    pub fn soc_temp_c(&self) -> Result<f64, BackendError> {
        if !self.gencmd_only {
            let mut buf = PropertyU32PairBuffer::encode(MBOX_TAG_GET_TEMPERATURE, 0);
            if self.ioctl_words(&mut buf.words).is_ok()
                && let Ok(milli_c) = buf.decode()
                && milli_c > 0
            {
                return Ok(milli_c as f64 / 1000.0);
            }
        }
        let raw = self.gencmd("measure_temp")?;
        parse_temp_vc(&raw)
            .ok_or_else(|| BackendError::Io(format!("unexpected temp response: {raw}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gencmd_buffer_encodes_header_and_command() {
        let buf = GencmdBuffer::encode("pmic_read_adc").unwrap();
        assert_eq!(buf.words[0], (GENCMD_TOTAL_WORDS * 4) as u32);
        assert_eq!(buf.words[1], MBOX_REQUEST);
        assert_eq!(buf.words[2], MBOX_TAG_GET_GENCMD_RESULT);
        assert_eq!(buf.words[3], (MAX_GENCMD_STRING + 4) as u32);
        assert_eq!(buf.words[5], 0);
        assert_eq!(buf.words[GENCMD_TOTAL_WORDS - 1], MBOX_TAG_END);

        let mut resp = buf;
        resp.words[1] = MBOX_RESPONSE_SUCCESS;
        let reply = b"temp=45.2'C\0";
        for (i, chunk) in reply.chunks(4).enumerate() {
            let mut arr = [0u8; 4];
            arr[..chunk.len()].copy_from_slice(chunk);
            resp.words[GENCMD_HEADER_WORDS + i] = u32::from_le_bytes(arr);
        }
        assert_eq!(resp.decode().unwrap(), "temp=45.2'C");
    }

    #[test]
    fn gencmd_buffer_reports_firmware_errors() {
        let mut buf = GencmdBuffer::encode("bad_cmd").unwrap();
        buf.words[1] = MBOX_RESPONSE_SUCCESS;
        buf.words[5] = 1;
        assert!(buf.decode().is_err());

        buf.words[1] = 0x8000_0001;
        buf.words[5] = 0;
        assert!(buf.decode().is_err());
    }

    #[test]
    fn property_pair_buffer_round_trip() {
        let mut buf =
            PropertyU32PairBuffer::encode(MBOX_TAG_GET_CLOCK_RATE_MEASURED, MBOX_CLOCK_V3D);
        assert_eq!(buf.words[0], 32);
        assert_eq!(buf.words[2], MBOX_TAG_GET_CLOCK_RATE_MEASURED);
        assert_eq!(buf.words[5], MBOX_CLOCK_V3D);

        buf.words[1] = MBOX_RESPONSE_SUCCESS;
        buf.words[6] = 910_000_000;
        assert_eq!(buf.decode().unwrap(), 910_000_000);
    }

    #[test]
    fn throttled_hex_parsing() {
        assert_eq!(parse_throttled_response("throttled=0x0\n"), Some(0));
        assert_eq!(
            parse_throttled_response("throttled=0x50005\n"),
            Some(0x50005)
        );
        assert_eq!(parse_throttled_response("invalid"), None);
    }
}
