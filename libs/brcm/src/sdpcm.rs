//! Broadcom SDPCM framing, BCDC and station control. All lengths checked
//! independently of the SDIO transfer padding.
use crate::Result;
pub fn record(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (&len, data) = bytes.split_first().ok_or("missing SSID")?;
    let (ssid, key) = data.split_at_checked(len as usize).ok_or("short SSID")?;
    if !(1..=32).contains(&len)
        || !(8..=63).contains(&key.len())
        || !key.iter().all(|b| matches!(b, 32..=126))
    {
        return Err("invalid WPA2 profile");
    }
    Ok((ssid, key))
}
pub fn header(buf: &mut [u8], seq: u8, channel: u8) -> Result<()> {
    let n = u16::try_from(buf.len()).map_err(|_| "packet too long")?;
    if n < 12 {
        return Err("short header");
    }
    buf[..12].fill(0);
    buf[..2].copy_from_slice(&n.to_le_bytes());
    buf[2..4].copy_from_slice(&(!n).to_le_bytes());
    buf[4] = seq;
    buf[5] = channel;
    buf[7] = 12;
    Ok(())
}
pub fn length(buf: &[u8]) -> Result<usize> {
    if buf.len() < 4 {
        return Err("short SDPCM");
    }
    let n = u16::from_le_bytes([buf[0], buf[1]]);
    if n == 0 && buf[2..4] == [0, 0] {
        return Ok(0);
    }
    if n < 12 || (!n).to_le_bytes() != buf[2..4] {
        return Err("bad SDPCM length");
    }
    Ok(n as usize)
}
pub enum Packet<'a> {
    Reply {
        tag: u16,
        failed: bool,
        data: &'a [u8],
    },
    Ethernet(&'a [u8]),
    Event {
        kind: u32,
        status: u32,
        flags: u16,
        data: &'a [u8],
    },
    Other,
}
pub fn parse(buf: &[u8]) -> Result<Packet<'_>> {
    let n = length(buf)?;
    if n < 12 || n > buf.len() || buf[7] < 12 {
        return Err("invalid SDPCM");
    }
    let body = buf.get(buf[7] as usize..n).ok_or("bad payload offset")?;
    let channel = buf[5] & 15;
    if body.is_empty() {
        return Ok(Packet::Other);
    }
    if channel == 0 {
        if body.len() < 16 {
            return Err("short BCDC reply");
        }
        return Ok(Packet::Reply {
            tag: u16::from_le_bytes([body[10], body[11]]),
            failed: body[8] & 1 != 0 || body[12..16] != [0; 4],
            data: &body[16..],
        });
    }
    if !matches!(channel, 1 | 2) {
        return Ok(Packet::Other);
    }
    if body.len() < 4 || body[0] >> 4 != 2 {
        return Err("invalid BCDC");
    }
    let eth = body.get(4 + 4 * body[3] as usize..).ok_or("short data")?;
    if channel == 2 {
        return Ok(Packet::Ethernet(eth));
    }
    if eth.len() < 72 || eth[12..14] != [0x88, 0x6c] || eth[19..22] != [0, 0x10, 0x18] {
        return Err("invalid vendor event");
    }
    let be = |i: usize| u32::from_be_bytes(eth[i..i + 4].try_into().unwrap());
    Ok(Packet::Event {
        kind: be(28),
        status: be(32),
        flags: u16::from_be_bytes([eth[26], eth[27]]),
        data: eth[72..].get(..be(44) as usize).ok_or("truncated event")?,
    })
}
pub fn scan_ssid(event: &[u8]) -> Option<&[u8]> {
    let bss = event.get(12..)?;
    let n = *bss.get(18)? as usize;
    (n <= 32).then(|| bss.get(19..19 + n)).flatten()
}
pub fn control(
    buf: &mut [u8],
    seq: u8,
    tag: u16,
    cmd: u32,
    set: bool,
    payload: &[u8],
) -> Result<()> {
    if buf.len() < 28 + payload.len() {
        return Err("short control buffer");
    }
    buf.fill(0);
    header(buf, seq, 0)?;
    buf[12..16].copy_from_slice(&cmd.to_le_bytes());
    let len = (buf.len() - 28) as u32;
    buf[16..20].copy_from_slice(&len.to_le_bytes());
    buf[20] = if set { 2 } else { 0 };
    buf[22..24].copy_from_slice(&tag.to_le_bytes());
    buf[28..28 + payload.len()].copy_from_slice(payload);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_packets() {
        let mut bytes = [0; 128];
        control(&mut bytes, 7, 42, 262, false, b"cur_etheraddr\0").unwrap();
        assert!(matches!(
            parse(&bytes),
            Ok(Packet::Reply {
                tag: 42,
                failed: false,
                ..
            })
        ));
        for i in 0..128 {
            assert!(parse(&bytes[..i]).is_err())
        }
        bytes[2] ^= 1;
        assert!(length(&bytes).is_err());
        header(&mut bytes, 0, 2).unwrap();
        bytes[12] = 32;
        bytes[15] = 0;
        assert!(matches!(parse(&bytes),Ok(Packet::Ethernet(p)) if p.len()==112));
        bytes[15] = 255;
        assert!(parse(&bytes).is_err());
        assert!(record(b"\x03labpassword").is_ok());
        assert!(record(b"\x03labshort").is_err());
        assert!(record(b"\xff").is_err());
    }
}

#[test]
fn scan_bounds() {
    let mut packet = [0; 124];
    header(&mut packet, 0, 1).unwrap();
    packet[12] = 32;
    let eth = &mut packet[16..];
    eth[12..14].copy_from_slice(&[0x88, 0x6c]);
    eth[19..22].copy_from_slice(&[0, 16, 24]);
    eth[31] = 69;
    eth[35] = 8;
    eth[47] = 36;
    eth[102] = 5;
    eth[103..].copy_from_slice(b"yarix");
    let Packet::Event {
        kind: 69,
        status: 8,
        data,
        ..
    } = parse(&packet).unwrap()
    else {
        panic!()
    };
    assert_eq!(scan_ssid(data), Some(&b"yarix"[..]));
    for end in 0..data.len() {
        assert!(scan_ssid(&data[..end]).is_none())
    }
    packet[16 + 47] += 1;
    assert!(parse(&packet).is_err());
}
