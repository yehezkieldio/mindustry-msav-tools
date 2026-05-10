use anyhow::{Context, Result, anyhow, bail};

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        if self.remaining() < len {
            bail!("unexpected EOF at byte {}, wanted {len} bytes", self.pos);
        }
        let start = self.pos;
        self.pos += len;
        Ok(&self.data[start..self.pos])
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn utf(&mut self) -> Result<String> {
        let len = self.u16()? as usize;
        let bytes = self.take(len)?;
        decode_modified_utf8(bytes)
    }

    pub fn chunk(&mut self) -> Result<(usize, &'a [u8])> {
        let length = self.i32()?;
        if length < 0 {
            bail!("negative chunk length {length}");
        }
        let start = self.pos;
        let data = self.take(length as usize)?;
        Ok((start, data))
    }

    pub fn skip_chunk(&mut self) -> Result<usize> {
        let length = self.i32()?;
        if length < 0 {
            bail!("negative chunk length {length}");
        }
        self.take(length as usize)?;
        Ok(length as usize)
    }

    pub fn skip_legacy_short_chunk(&mut self) -> Result<usize> {
        let length = self.u16()? as usize;
        self.take(length)?;
        Ok(length)
    }
}

pub fn write_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn write_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn write_utf(out: &mut Vec<u8>, value: &str) -> Result<()> {
    let mut bytes = Vec::with_capacity(value.len());
    for unit in value.encode_utf16() {
        if unit != 0 && unit <= 0x7f {
            bytes.push(unit as u8);
        } else if unit <= 0x07ff {
            bytes.push((0xc0 | ((unit >> 6) & 0x1f)) as u8);
            bytes.push((0x80 | (unit & 0x3f)) as u8);
        } else {
            bytes.push((0xe0 | ((unit >> 12) & 0x0f)) as u8);
            bytes.push((0x80 | ((unit >> 6) & 0x3f)) as u8);
            bytes.push((0x80 | (unit & 0x3f)) as u8);
        }
    }

    let len: u16 = bytes
        .len()
        .try_into()
        .with_context(|| format!("string too long for DataOutput.writeUTF: {value}"))?;
    write_u16(out, len);
    out.extend_from_slice(&bytes);
    Ok(())
}

fn decode_modified_utf8(bytes: &[u8]) -> Result<String> {
    let mut units = Vec::<u16>::with_capacity(bytes.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b >> 7 == 0 {
            units.push(b as u16);
            i += 1;
        } else if (b & 0xe0) == 0xc0 {
            if i + 1 >= bytes.len() {
                bail!("truncated modified UTF-8 sequence");
            }
            let b2 = bytes[i + 1];
            if (b2 & 0xc0) != 0x80 {
                bail!("invalid modified UTF-8 continuation byte");
            }
            units.push((((b & 0x1f) as u16) << 6) | ((b2 & 0x3f) as u16));
            i += 2;
        } else if (b & 0xf0) == 0xe0 {
            if i + 2 >= bytes.len() {
                bail!("truncated modified UTF-8 sequence");
            }
            let b2 = bytes[i + 1];
            let b3 = bytes[i + 2];
            if (b2 & 0xc0) != 0x80 || (b3 & 0xc0) != 0x80 {
                bail!("invalid modified UTF-8 continuation byte");
            }
            units.push(
                (((b & 0x0f) as u16) << 12) | (((b2 & 0x3f) as u16) << 6) | ((b3 & 0x3f) as u16),
            );
            i += 3;
        } else {
            return Err(anyhow!("unsupported modified UTF-8 leading byte 0x{b:02x}"));
        }
    }

    String::from_utf16(&units).context("decoding UTF-16 units from modified UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modified_utf_round_trips_java_nul_and_surrogates() {
        let original = "stone\0core-\u{1f680}";
        let mut bytes = Vec::new();
        write_utf(&mut bytes, original).unwrap();

        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.utf().unwrap(), original);
        assert_eq!(reader.remaining(), 0);
    }

    #[test]
    fn reader_reports_underflow_at_current_position() {
        let mut reader = Reader::new(&[1, 2, 3]);
        reader.take(2).unwrap();

        let error = reader.take(2).unwrap_err().to_string();
        assert!(error.contains("byte 2"));
    }
}
