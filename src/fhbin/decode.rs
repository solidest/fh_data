use crate::doc::View;
use crate::error::{Error, ErrorCode, Result};
use crate::fhbin::varint::{decode_varint, zigzag_decode};
use crate::node::{KeyRef, Node, ValueTag, NO_KEY};
use crate::validate::validate_wide_object_keys_unique;

const HEADER_LEN: usize = 24;

#[derive(Clone, Copy)]
struct DecFrame {
    remaining: u32,
    node_idx: u32,
    len_mask: u64,
    is_object: bool,
    track_dup: bool,
}

const EMPTY_FRAME: DecFrame = DecFrame {
    remaining: 0,
    node_idx: 0,
    len_mask: 0,
    is_object: false,
    track_dup: false,
};

#[inline]
fn read_u32(input: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([input[off], input[off + 1], input[off + 2], input[off + 3]])
}

#[inline]
fn initial_decode_capacity(node_len_us: usize) -> usize {
    (node_len_us / 32 + 8).clamp(32, 1 << 20)
}

/// Grows a decode table based on the observed bytes-per-entry ratio so that
/// dense or string-heavy node streams need at most one reallocation.
/// Grows a decode table based on the observed bytes-per-entry ratio so that
/// dense or string-heavy node streams need at most one reallocation.
#[cold]
#[inline(never)]
fn grow_decode_table<T>(vec: &mut Vec<T>, pos: usize, node_start: usize, node_len_us: usize) {
    let consumed = pos.saturating_sub(node_start).max(1) as u128;
    let max_cap = node_len_us.max(1);
    let count = vec.len().max(1) as u128;
    let est = (count * node_len_us as u128 / consumed).min(max_cap as u128) as usize;
    let target = est
        .saturating_add(est / 4)
        .saturating_add(32)
        .min(max_cap)
        .max(vec.len() + 1);
    vec.reserve_exact(target.saturating_sub(vec.len()));
}

/// Fast path for small root objects with inline keys and scalar values only.
/// Falls back to the general decoder (`Ok(None)`) for anything else, leaving no
/// observable state behind.
#[inline]
fn try_decode_small_root_object(
    input: &[u8],
    node_start: usize,
    node_end: usize,
) -> Result<Option<(Vec<Node>, Vec<KeyRef>)>> {
    if input[node_start] != 0x08 {
        return Ok(None);
    }
    let mut pos = node_start + 1;
    let cc_u64 = decode_varint(input, &mut pos, node_end)?;
    if cc_u64 > (node_end - pos) as u64 {
        return Err(Error::new(ErrorCode::Truncated, pos as u32));
    }
    if cc_u64 > 8 {
        return Ok(None);
    }
    let cc = cc_u64 as usize;
    if cc == 0 {
        if pos != node_end {
            return Err(Error::new(ErrorCode::InvalidStructure, pos as u32));
        }
        let nodes = vec![Node::container(ValueTag::Object, 0, 1)];
        return Ok(Some((nodes, Vec::new())));
    }
    let mut nodes_arr = [Node::null(); 9];
    let mut keys_arr = [KeyRef::new(0, 0); 8];
    for i in 0..cc {
        let len_u64 = decode_varint(input, &mut pos, node_end)?;
        if len_u64 > (node_end - pos) as u64 {
            return Err(Error::new(ErrorCode::Truncated, pos as u32));
        }
        let len = len_u64 as usize;
        let off = pos;
        pos += len;
        for kr in &keys_arr[..i] {
            if kr.len as usize == len
                && input[kr.off as usize..kr.off as usize + kr.len as usize]
                    == input[off..off + len]
            {
                return Err(Error::new(ErrorCode::DuplicateKey, off as u32));
            }
        }
        keys_arr[i] = KeyRef::new(off as u32, len as u32);
        if pos >= node_end {
            return Err(Error::new(ErrorCode::UnexpectedEof, pos as u32));
        }
        let tag_pos = pos;
        let tag_byte = input[pos];
        pos += 1;
        let node = match tag_byte {
            0x00 => Node::null(),
            0x01 => Node::bool(false),
            0x02 => Node::bool(true),
            0x03 => {
                let u = decode_varint(input, &mut pos, node_end)?;
                Node::int(zigzag_decode(u))
            }
            0x04 => {
                if node_end - pos < 8 {
                    return Err(Error::new(ErrorCode::UnexpectedEof, pos as u32));
                }
                let bits = u64::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                    input[pos + 4],
                    input[pos + 5],
                    input[pos + 6],
                    input[pos + 7],
                ]);
                pos += 8;
                Node::new_scalar(ValueTag::Dec, bits, 0)
            }
            0x05 | 0x06 => {
                let len_u64 = decode_varint(input, &mut pos, node_end)?;
                if len_u64 > (node_end - pos) as u64 {
                    return Err(Error::new(ErrorCode::Truncated, pos as u32));
                }
                let len = len_u64 as usize;
                let off = pos;
                pos += len;
                let tag = if tag_byte == 0x05 {
                    ValueTag::Text
                } else {
                    ValueTag::Bin
                };
                Node::bytes_node(tag, off as u32, len as u32, 0)
            }
            0x07 | 0x08 => return Ok(None),
            _ => return Err(Error::new(ErrorCode::InvalidTag, tag_pos as u32)),
        };
        let mut node = node;
        node.key = i as u32;
        nodes_arr[i + 1] = node;
    }
    if pos != node_end {
        return Err(Error::new(ErrorCode::InvalidStructure, pos as u32));
    }
    nodes_arr[0] = Node::container(ValueTag::Object, cc as u32, (cc + 1) as u32);
    Ok(Some((
        nodes_arr[..cc + 1].to_vec(),
        keys_arr[..cc].to_vec(),
    )))
}

pub(crate) fn decode_into(input: &[u8]) -> Result<(Vec<Node>, Vec<KeyRef>)> {
    if input.len() < HEADER_LEN {
        return Err(Error::new(ErrorCode::Truncated, input.len() as u32));
    }
    if &input[0..4] != b"FHB1" {
        return Err(Error::new(ErrorCode::InvalidHeader, 0));
    }
    if input[4] != 1 {
        return Err(Error::new(ErrorCode::UnsupportedVersion, 4));
    }
    let flags = input[5];
    if flags & !0x03 != 0 {
        return Err(Error::new(ErrorCode::InvalidHeader, 5));
    }
    let reserved = u16::from_le_bytes([input[6], input[7]]);
    if reserved != 0 {
        return Err(Error::new(ErrorCode::InvalidHeader, 6));
    }
    let total_len = read_u32(input, 8) as usize;
    if total_len > input.len() {
        return Err(Error::new(ErrorCode::Truncated, input.len() as u32));
    }
    if total_len < input.len() {
        return Err(Error::new(ErrorCode::InvalidStructure, total_len as u32));
    }
    let node_len = read_u32(input, 12) as u64;
    let dict_len = read_u32(input, 16) as u64;
    let extra_len = read_u32(input, 20) as u64;
    let sum = HEADER_LEN as u64 + node_len + dict_len + extra_len;
    if sum > u32::MAX as u64 || sum != total_len as u64 {
        return Err(Error::new(ErrorCode::InvalidHeader, 8));
    }
    let dict_flag = flags & 0x01 != 0;
    let extra_flag = flags & 0x02 != 0;
    if dict_flag != (dict_len > 0) || extra_flag != (extra_len > 0) {
        return Err(Error::new(ErrorCode::InvalidHeader, 5));
    }

    let node_start = HEADER_LEN;
    let node_len_us = node_len as usize;
    let node_end = node_start
        .checked_add(node_len_us)
        .ok_or(Error::new(ErrorCode::InvalidHeader, 12))?;
    let dict_len_us = dict_len as usize;
    let dict_end = node_end
        .checked_add(dict_len_us)
        .ok_or(Error::new(ErrorCode::InvalidHeader, 16))?;
    let extra_len_us = extra_len as usize;
    let extra_end = dict_end
        .checked_add(extra_len_us)
        .ok_or(Error::new(ErrorCode::InvalidHeader, 20))?;
    if extra_end != input.len() {
        return Err(Error::new(ErrorCode::InvalidHeader, 20));
    }

    // Parse the key dictionary segment first (if present).
    let mut keys: Vec<KeyRef> = Vec::new();
    if dict_flag {
        let mut dpos = node_end;
        let entry_count_u64 = decode_varint(input, &mut dpos, dict_end)?;
        if entry_count_u64 > u32::MAX as u64 {
            return Err(Error::new(ErrorCode::LimitExceeded, dpos as u32));
        }
        let entry_count = entry_count_u64 as usize;
        if entry_count > dict_end - dpos {
            return Err(Error::new(ErrorCode::InvalidStructure, dpos as u32));
        }
        keys.reserve(entry_count);
        for _ in 0..entry_count {
            let len_u64 = decode_varint(input, &mut dpos, dict_end)?;
            if len_u64 > (dict_end - dpos) as u64 {
                return Err(Error::new(ErrorCode::Truncated, dpos as u32));
            }
            let len = len_u64 as usize;
            let off = dpos;
            dpos += len;
            keys.push(KeyRef::new(off as u32, len as u32));
        }
        if dpos != dict_end {
            return Err(Error::new(ErrorCode::InvalidStructure, dpos as u32));
        }
    }
    let dict_unique = if dict_flag && keys.len() > 1 {
        dict_entries_unique(input, &keys)
    } else {
        true
    };
    let fast_dict = dict_flag && dict_unique && keys.len() <= 64;

    if !dict_flag && extra_len_us == 0 && node_len_us > 0 && node_len_us <= 128 {
        if let Some(result) = try_decode_small_root_object(input, node_start, node_end)? {
            return Ok(result);
        }
    }

    // Cheaply peek the root container's child count (without consuming the
    // stream) to tighten initial capacities for root-array/root-object docs.
    let (root_lower_nodes, root_object_children) = if node_len_us > 0 {
        let tag = input[node_start];
        if tag == 0x07 || tag == 0x08 {
            let mut p = node_start + 1;
            match decode_varint(input, &mut p, node_end) {
                Ok(cc) if cc <= u32::MAX as u64 => {
                    let cc = cc as usize;
                    let lower = cc.saturating_add(1);
                    let obj = if tag == 0x08 { cc } else { 0 };
                    (lower, obj)
                }
                _ => (0, 0),
            }
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    let initial_nodes = initial_decode_capacity(node_len_us)
        .max(root_lower_nodes)
        .min(1 << 23);
    let initial_keys = if root_object_children > 0 {
        root_object_children.clamp(32, 1 << 20)
    } else {
        initial_decode_capacity(node_len_us)
    };
    let mut nodes: Vec<Node> = Vec::with_capacity(initial_nodes);
    let mut frames = [EMPTY_FRAME; 128];
    let mut sp = 0usize;
    let mut pos = node_start;
    let mut first = true;
    let mut has_wide_object = false;

    loop {
        if !first {
            while sp > 0 && frames[sp - 1].remaining == 0 {
                let node_idx = frames[sp - 1].node_idx;
                sp -= 1;
                let sub = nodes.len() as u32 - node_idx;
                nodes[node_idx as usize].set_subtree_size(sub);
            }
            if sp == 0 {
                break;
            }
        }

        // Fast path for runs of scalar children of an array (no keys, no
        // frame bookkeeping beyond the direct parent count).
        if !first && sp > 0 && !frames[sp - 1].is_object {
            let mut processed = false;
            loop {
                if frames[sp - 1].remaining == 0 || pos >= node_end {
                    break;
                }
                let tag_byte = input[pos];
                let node = match tag_byte {
                    0x00 => {
                        pos += 1;
                        Node::null()
                    }
                    0x01 => {
                        pos += 1;
                        Node::bool(false)
                    }
                    0x02 => {
                        pos += 1;
                        Node::bool(true)
                    }
                    0x03 => {
                        pos += 1;
                        let u = decode_varint(input, &mut pos, node_end)?;
                        Node::int(zigzag_decode(u))
                    }
                    0x04 => {
                        pos += 1;
                        if node_end - pos < 8 {
                            return Err(Error::new(ErrorCode::UnexpectedEof, pos as u32));
                        }
                        let bits = u64::from_le_bytes([
                            input[pos],
                            input[pos + 1],
                            input[pos + 2],
                            input[pos + 3],
                            input[pos + 4],
                            input[pos + 5],
                            input[pos + 6],
                            input[pos + 7],
                        ]);
                        pos += 8;
                        Node::new_scalar(ValueTag::Dec, bits, 0)
                    }
                    0x05 | 0x06 => {
                        pos += 1;
                        let len_u64 = decode_varint(input, &mut pos, node_end)?;
                        if len_u64 > (node_end - pos) as u64 {
                            return Err(Error::new(ErrorCode::Truncated, pos as u32));
                        }
                        let len = len_u64 as usize;
                        let off = pos;
                        pos += len;
                        let tag = if tag_byte == 0x05 {
                            ValueTag::Text
                        } else {
                            ValueTag::Bin
                        };
                        Node::bytes_node(tag, off as u32, len as u32, 0)
                    }
                    _ => break,
                };
                if nodes.len() == nodes.capacity() {
                    grow_decode_table(&mut nodes, pos, node_start, node_len_us);
                }
                nodes.push(node);
                processed = true;
                frames[sp - 1].remaining -= 1;
                if frames[sp - 1].remaining == 0 {
                    let node_idx = frames[sp - 1].node_idx;
                    sp -= 1;
                    let sub = nodes.len() as u32 - node_idx;
                    nodes[node_idx as usize].set_subtree_size(sub);
                    break;
                }
            }
            if processed {
                continue;
            }
        }

        let mut parent_is_object = false;
        let mut key_idx_val: u32 = NO_KEY;
        if !first {
            let top_idx = sp - 1;
            parent_is_object = frames[top_idx].is_object;
            if parent_is_object {
                let (key_off, key_len) = if dict_flag {
                    let di = decode_varint(input, &mut pos, node_end)?;
                    if di >= keys.len() as u64 {
                        return Err(Error::new(ErrorCode::InvalidStructure, pos as u32));
                    }
                    key_idx_val = di as u32;
                    if fast_dict {
                        (0usize, 0usize)
                    } else {
                        let kr = keys[di as usize];
                        (kr.off as usize, kr.len as usize)
                    }
                } else {
                    let len_u64 = decode_varint(input, &mut pos, node_end)?;
                    if len_u64 > (node_end - pos) as u64 {
                        return Err(Error::new(ErrorCode::Truncated, pos as u32));
                    }
                    let len = len_u64 as usize;
                    let off = pos;
                    pos += len;
                    if keys.capacity() == 0 {
                        keys.reserve(initial_keys);
                    }
                    if keys.len() == keys.capacity() {
                        grow_decode_table(&mut keys, pos, node_start, node_len_us);
                    }
                    key_idx_val = keys.len() as u32;
                    keys.push(KeyRef::new(off as u32, len as u32));
                    (off, len)
                };
                if frames[top_idx].track_dup {
                    if fast_dict {
                        let bit = 1u64 << key_idx_val;
                        let frame = &mut frames[top_idx];
                        if frame.len_mask & bit != 0 {
                            return Err(Error::new(ErrorCode::DuplicateKey, key_off as u32));
                        }
                        frame.len_mask |= bit;
                    } else {
                        let bit = 1u64 << ((key_len as u32) & 63);
                        if frames[top_idx].len_mask & bit != 0 {
                            let cur = &input[key_off..key_off + key_len];
                            let obj_idx = frames[top_idx].node_idx as usize;
                            let mut c = obj_idx + 1;
                            while c < nodes.len() {
                                let child = nodes[c];
                                if child.key != NO_KEY {
                                    if let Some(&kr) = keys.get(child.key as usize) {
                                        if kr.len as usize == key_len
                                            && &input
                                                [kr.off as usize..kr.off as usize + kr.len as usize]
                                                == cur
                                        {
                                            return Err(Error::new(
                                                ErrorCode::DuplicateKey,
                                                key_off as u32,
                                            ));
                                        }
                                    }
                                }
                                c += child.subtree_size() as usize;
                            }
                        }
                        frames[top_idx].len_mask |= bit;
                    }
                }
            }
            frames[top_idx].remaining -= 1;
        }

        if pos >= node_end {
            return Err(Error::new(ErrorCode::UnexpectedEof, pos as u32));
        }
        let tag_pos = pos;
        let tag_byte = input[pos];
        pos += 1;

        let mut node;
        let mut push_cc: u32 = 0;
        let mut push_obj = false;
        match tag_byte {
            0x00 => node = Node::null(),
            0x01 => node = Node::bool(false),
            0x02 => node = Node::bool(true),
            0x03 => {
                let u = decode_varint(input, &mut pos, node_end)?;
                node = Node::int(zigzag_decode(u));
            }
            0x04 => {
                if node_end - pos < 8 {
                    return Err(Error::new(ErrorCode::UnexpectedEof, pos as u32));
                }
                let bits = u64::from_le_bytes([
                    input[pos],
                    input[pos + 1],
                    input[pos + 2],
                    input[pos + 3],
                    input[pos + 4],
                    input[pos + 5],
                    input[pos + 6],
                    input[pos + 7],
                ]);
                pos += 8;
                node = Node::new_scalar(ValueTag::Dec, bits, 0);
            }
            0x05 | 0x06 => {
                let len_u64 = decode_varint(input, &mut pos, node_end)?;
                if len_u64 > (node_end - pos) as u64 {
                    return Err(Error::new(ErrorCode::Truncated, pos as u32));
                }
                let len = len_u64 as usize;
                let off = pos;
                pos += len;
                let tag = if tag_byte == 0x05 {
                    ValueTag::Text
                } else {
                    ValueTag::Bin
                };
                node = Node::bytes_node(tag, off as u32, len as u32, 0);
            }
            0x07 | 0x08 => {
                if sp >= 128 {
                    return Err(Error::new(ErrorCode::DepthLimit, tag_pos as u32));
                }
                let cc_u64 = decode_varint(input, &mut pos, node_end)?;
                if cc_u64 > (node_end - pos) as u64 {
                    return Err(Error::new(ErrorCode::Truncated, pos as u32));
                }
                let cc = cc_u64 as u32;
                let tag = if tag_byte == 0x07 {
                    ValueTag::Array
                } else {
                    ValueTag::Object
                };
                node = if cc == 0 {
                    Node::container(tag, 0, 1)
                } else {
                    Node::container(tag, cc, 0)
                };
                if cc > 0 {
                    push_cc = cc;
                    push_obj = tag == ValueTag::Object;
                    if push_obj && cc > 8 {
                        has_wide_object = true;
                    }
                }
            }
            _ => return Err(Error::new(ErrorCode::InvalidTag, tag_pos as u32)),
        }

        if first {
            node.key = NO_KEY;
        } else {
            node.key = if parent_is_object {
                key_idx_val
            } else {
                NO_KEY
            };
        }

        if nodes.len() == nodes.capacity() {
            grow_decode_table(&mut nodes, pos, node_start, node_len_us);
        }
        let node_idx = nodes.len() as u32;
        nodes.push(node);
        if push_cc > 0 {
            frames[sp].remaining = push_cc;
            frames[sp].is_object = push_obj;
            frames[sp].node_idx = node_idx;
            frames[sp].track_dup = push_obj && (2..=8).contains(&push_cc);
            frames[sp].len_mask = 0;
            sp += 1;
        }
        first = false;
    }

    if pos != node_end {
        return Err(Error::new(ErrorCode::InvalidStructure, pos as u32));
    }
    if nodes.is_empty() {
        return Err(Error::new(ErrorCode::InvalidStructure, HEADER_LEN as u32));
    }

    // Small objects were checked incrementally while parsing; check wide
    // objects here in O(m log m).
    if has_wide_object {
        let view = View {
            nodes: &nodes,
            keys: &keys,
            primary: input,
            aux: &[],
        };
        validate_wide_object_keys_unique(&view)?;
    }

    Ok((nodes, keys))
}

fn dict_entries_unique(input: &[u8], keys: &[KeyRef]) -> bool {
    let k = keys.len();
    if k <= 32 {
        for i in 0..k {
            let a = keys[i];
            let sa = &input[a.off as usize..(a.off + a.len) as usize];
            for &b in &keys[i + 1..k] {
                if a.len == b.len {
                    let sb = &input[b.off as usize..(b.off + b.len) as usize];
                    if sa == sb {
                        return false;
                    }
                }
            }
        }
        return true;
    }
    let mut scratch: Vec<(u64, &[u8])> = Vec::with_capacity(k);
    for kr in keys {
        let s = &input[kr.off as usize..(kr.off + kr.len) as usize];
        let mut h = 0xcbf29ce484222325u64;
        for &b in s {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        scratch.push((h, s));
    }
    scratch.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    for w in scratch.windows(2) {
        if w[0].1.len() == w[1].1.len() && w[0].1 == w[1].1 {
            return false;
        }
    }
    true
}
