//! Internal helper for building RFC 6901 pointers from owned path segments.

#[derive(Clone)]
pub(crate) enum OwnedSeg {
    Key(Vec<u8>),
    Index(u32),
}

pub(crate) fn write_owned_pointer(segs: &[OwnedSeg], out: &mut Vec<u8>) {
    for seg in segs {
        out.push(b'/');
        match seg {
            OwnedSeg::Key(key) => {
                for &b in key {
                    if b == b'~' {
                        out.extend_from_slice(b"~0");
                    } else if b == b'/' {
                        out.extend_from_slice(b"~1");
                    } else {
                        out.push(b);
                    }
                }
            }
            OwnedSeg::Index(i) => {
                let mut buf = [0u8; 10];
                let mut n = 0usize;
                let mut v = *i;
                if v == 0 {
                    buf[0] = b'0';
                    n = 1;
                } else {
                    let mut tmp = [0u8; 10];
                    let mut k = 0usize;
                    while v > 0 {
                        tmp[k] = b'0' + (v % 10) as u8;
                        v /= 10;
                        k += 1;
                    }
                    while k > 0 {
                        k -= 1;
                        buf[n] = tmp[k];
                        n += 1;
                    }
                }
                out.extend_from_slice(&buf[..n]);
            }
        }
    }
}

pub(crate) fn owned_pointer(segs: &[OwnedSeg]) -> String {
    let mut bytes = Vec::new();
    write_owned_pointer(segs, &mut bytes);
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}
