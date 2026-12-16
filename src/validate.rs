use crate::doc::View;
use crate::error::{Error, ErrorCode, Result};
use crate::node::{Node, ValueTag, DATA_AUX, KEY_AUX, NO_KEY, RESERVED_FLAGS, TEXT_VALIDATED};

#[derive(Clone, Copy)]
struct Frame {
    end: usize,
    remaining: u32,
    is_object: bool,
}

const EMPTY_FRAME: Frame = Frame {
    end: 0,
    remaining: 0,
    is_object: false,
};

pub(crate) fn validate_view(view: &View<'_>, strict: bool) -> Result<()> {
    let nodes = view.nodes;
    let len = nodes.len();
    if len == 0 {
        return Err(Error::new(ErrorCode::InvalidStructure, 0));
    }
    if len > u32::MAX as usize {
        return Err(Error::new(ErrorCode::LimitExceeded, 0));
    }

    let mut stack = [EMPTY_FRAME; 128];
    let mut sp = 0usize;
    let mut root_end = 0usize;

    for (i, &node) in nodes.iter().enumerate() {
        // Pop frames whose subtree ends here.
        while sp > 0 && stack[sp - 1].end == i {
            if stack[sp - 1].remaining != 0 {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            sp -= 1;
        }
        if sp > 0 && i > stack[sp - 1].end {
            return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
        }

        let is_root = i == 0;
        let mut parent_is_object = false;
        if is_root {
            if sp != 0 {
                return Err(Error::new(ErrorCode::InvalidStructure, 0));
            }
        } else {
            if sp == 0 {
                // More than one root / trailing orphan nodes.
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            let parent = &mut stack[sp - 1];
            if parent.remaining == 0 || i >= parent.end {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            parent.remaining -= 1;
            parent_is_object = parent.is_object;
        }

        let tag = validate_node_fields(view, &node, i as u32)?;

        // Key presence rules.
        if is_root {
            if node.key != NO_KEY {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
        } else if parent_is_object {
            if node.key == NO_KEY {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
        } else if node.key != NO_KEY {
            return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
        }

        // Key index and bytes bounds.
        if node.key != NO_KEY {
            if (node.key as usize) >= view.keys.len() {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            if view.node_key_bytes(node).is_none() {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
        }

        if tag.is_container() {
            if sp >= 128 {
                return Err(Error::new(ErrorCode::DepthLimit, i as u32));
            }
            let sub = node.subtree_size() as usize;
            if sub == 0 {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            let end = i
                .checked_add(sub)
                .ok_or(Error::new(ErrorCode::InvalidStructure, i as u32))?;
            if end > len {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            if sp > 0 && end > stack[sp - 1].end {
                return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
            }
            if is_root {
                if end != len {
                    return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
                }
                root_end = end;
            }
            let cc = node.child_count();
            if cc == 0 {
                if sub != 1 {
                    return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
                }
            } else {
                if (cc as usize) + 1 > sub {
                    return Err(Error::new(ErrorCode::InvalidStructure, i as u32));
                }
                stack[sp] = Frame {
                    end,
                    remaining: cc,
                    is_object: tag == ValueTag::Object,
                };
                sp += 1;
            }
        } else if is_root {
            if len != 1 {
                return Err(Error::new(ErrorCode::InvalidStructure, 1));
            }
            root_end = 1;
        }
    }

    while sp > 0 {
        let f = stack[sp - 1];
        if f.end != len || f.remaining != 0 {
            return Err(Error::new(ErrorCode::InvalidStructure, len as u32));
        }
        sp -= 1;
    }
    if root_end != len {
        return Err(Error::new(ErrorCode::InvalidStructure, 0));
    }

    if strict {
        validate_text_utf8(view)?;
        validate_object_keys_unique(view)?;
    }
    Ok(())
}

fn validate_node_fields(view: &View<'_>, node: &Node, pos: u32) -> Result<ValueTag> {
    let tag = ValueTag::from_u8(node.tag).ok_or(Error::new(ErrorCode::InvalidTag, pos))?;
    if node.flags & RESERVED_FLAGS != 0 || node._pad != 0 {
        return Err(Error::new(ErrorCode::InvalidStructure, pos));
    }
    if tag != ValueTag::Text && node.flags & TEXT_VALIDATED != 0 {
        return Err(Error::new(ErrorCode::InvalidStructure, pos));
    }
    if node.flags & DATA_AUX != 0 && !matches!(tag, ValueTag::Text | ValueTag::Bin) {
        return Err(Error::new(ErrorCode::InvalidStructure, pos));
    }
    if node.flags & KEY_AUX != 0 && node.key == NO_KEY {
        return Err(Error::new(ErrorCode::InvalidStructure, pos));
    }
    match tag {
        ValueTag::Null => {
            if node.data != 0 {
                return Err(Error::new(ErrorCode::InvalidStructure, pos));
            }
        }
        ValueTag::Bool => {
            if node.data > 1 {
                return Err(Error::new(ErrorCode::InvalidStructure, pos));
            }
        }
        ValueTag::Int | ValueTag::Dec => {}
        ValueTag::Text | ValueTag::Bin => {
            if view.node_data_bytes(*node).is_none() {
                return Err(Error::new(ErrorCode::InvalidStructure, pos));
            }
        }
        ValueTag::Array | ValueTag::Object => {}
    }
    Ok(tag)
}

fn validate_text_utf8(view: &View<'_>) -> Result<()> {
    for (i, &node) in view.nodes.iter().enumerate() {
        if node.tag() == ValueTag::Text {
            let bytes = view
                .node_data_bytes(node)
                .ok_or(Error::new(ErrorCode::InvalidStructure, i as u32))?;
            if core::str::from_utf8(bytes).is_err() {
                return Err(Error::new(ErrorCode::InvalidUtf8, i as u32));
            }
        }
    }
    Ok(())
}

#[inline]
fn fnv_key(bytes: &[u8]) -> u64 {
    // Fast deterministic 64-bit key hash (not part of any serialized format).
    let mut h: u64 = 0x9e3779b97f4a7c15 ^ (bytes.len() as u64);
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let v = u64::from_le_bytes(c.try_into().unwrap());
        h ^= v.wrapping_mul(0xbf58476d1ce4e5b9);
        h = h.rotate_left(27).wrapping_mul(0x94d049bb133111eb);
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut tail = 0u64;
        for (i, &b) in rem.iter().enumerate() {
            tail |= (b as u64) << (i * 8);
        }
        h ^= tail.wrapping_mul(0xbf58476d1ce4e5b9);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    h ^ (h >> 31)
}

/// Reusable open-addressing set for wide-object key uniqueness validation.
/// Stores a 32-bit hash and the member node id; exact bytes are compared on
/// hash hits so collisions never weaken correctness.
struct KeySet {
    slots: Vec<u64>,
    mask: usize,
}

impl KeySet {
    fn new() -> KeySet {
        KeySet {
            slots: Vec::new(),
            mask: 0,
        }
    }

    fn reset(&mut self, members: u32) {
        let cap = (members as usize)
            .saturating_mul(3)
            .saturating_div(2)
            .next_power_of_two()
            .max(8);
        if self.slots.len() < cap {
            self.slots.resize(cap, u64::MAX);
        }
        self.mask = cap - 1;
        self.slots[..cap].fill(u64::MAX);
    }

    #[inline]
    fn insert_or_duplicate(
        &mut self,
        view: &View<'_>,
        node_id: u32,
        key: &[u8],
        hash32: u32,
    ) -> bool {
        let mut pos = (hash32 as usize) & self.mask;
        loop {
            let slot = self.slots[pos];
            let existing_id = slot as u32;
            if existing_id == u32::MAX {
                self.slots[pos] = ((hash32 as u64) << 32) | node_id as u64;
                return false;
            }
            if ((slot >> 32) as u32) == hash32 {
                if let Some(existing) = view.nodes.get(existing_id as usize) {
                    if let Some(ek) = view.node_key_bytes(*existing) {
                        if ek.len() == key.len() && ek == key {
                            return true;
                        }
                    }
                }
            }
            pos = (pos + 1) & self.mask;
        }
    }
}

fn validate_objects_unique(view: &View<'_>, min_members: u32) -> Result<()> {
    let nodes = view.nodes;
    let mut keyset = KeySet::new();
    for (i, &node) in nodes.iter().enumerate() {
        if node.tag() != ValueTag::Object {
            continue;
        }
        let m = node.child_count();
        if m < min_members || m <= 1 {
            continue;
        }
        if m <= 32 {
            let mut keys: [&[u8]; 32] = [&[]; 32];
            let mut c = i + 1;
            for slot in keys.iter_mut().take(m as usize) {
                let nc = *nodes
                    .get(c)
                    .ok_or(Error::new(ErrorCode::InvalidStructure, c as u32))?;
                *slot = view.node_key_bytes(nc).unwrap_or(&[]);
                c += nc.subtree_size() as usize;
            }
            let m = m as usize;
            for (a, &ka) in keys.iter().enumerate().take(m) {
                for &kb in &keys[a + 1..m] {
                    if ka.len() == kb.len() && ka == kb {
                        return Err(Error::new(ErrorCode::DuplicateKey, i as u32));
                    }
                }
            }
        } else {
            keyset.reset(m);
            let mut c = i + 1;
            for _ in 0..m {
                let nc = *nodes
                    .get(c)
                    .ok_or(Error::new(ErrorCode::InvalidStructure, c as u32))?;
                let key = view.node_key_bytes(nc).unwrap_or(&[]);
                let hash32 = fnv_key(key) as u32;
                if keyset.insert_or_duplicate(view, c as u32, key, hash32) {
                    return Err(Error::new(ErrorCode::DuplicateKey, i as u32));
                }
                c += nc.subtree_size() as usize;
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_object_keys_unique(view: &View<'_>) -> Result<()> {
    validate_objects_unique(view, 2)
}

/// Checks key uniqueness only for wide objects (child_count > 8). Used by the
/// decoder because small objects are checked incrementally while parsing.
pub(crate) fn validate_wide_object_keys_unique(view: &View<'_>) -> Result<()> {
    validate_objects_unique(view, 9)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::View;
    use crate::node::TEXT_VALIDATED;

    #[test]
    fn text_validated_flag_only_allowed_on_text() {
        let nodes = [Node::bytes_node(ValueTag::Bin, 0, 0, TEXT_VALIDATED)];
        let view = View {
            nodes: &nodes,
            keys: &[],
            primary: &[],
            aux: &[],
        };
        assert_eq!(
            validate_view(&view, false).unwrap_err().code(),
            ErrorCode::InvalidStructure
        );
        assert_eq!(
            validate_view(&view, true).unwrap_err().code(),
            ErrorCode::InvalidStructure
        );

        let ok_nodes = [Node::bytes_node(ValueTag::Text, 0, 0, TEXT_VALIDATED)];
        let ok = View {
            nodes: &ok_nodes,
            keys: &[],
            primary: &[],
            aux: &[],
        };
        validate_view(&ok, true).unwrap();
    }
}
