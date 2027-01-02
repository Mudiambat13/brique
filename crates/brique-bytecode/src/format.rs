//! `.bbc` binary container.
//!
//! ```text
//! magic        4 bytes   "BQBC"
//! version      u16 LE    FORMAT_VERSION (28 since `TASK`; 25 since `IO` has `image_resize`; 24 since `IO` has `http_receive`; 23 since `IO` has `sha256`; 22 since `ATTEMPT`, and passwords in `IO`; 21 since `JSON`; 20 since `IO_START`; 19 since `IO` has the system functions; 18 since `SHOW` and the globals; 17 since `STR` `ParseInt` returns a `Result`; 16 since `UNWRAP`, the built-in `Result` enum and `IO` returning it; 15 since `SPAWN`/`AWAIT`/`YIELD`; 14 added `externs` and `CALL_EXTERN`; 13 added `IO`; 12 added `MATH`; 11 added `LIST`; 10 added `STR`; 9 added `ASSERT_FAIL`; 8 added fused instructions)
//! reserved     u16 LE    must be 0 (flags / target info, none defined yet)
//! global_count u32 LE    global slots (added with format 18)
//! const_count  u32 LE
//!   const*     tag u8 (1 = string) · len u32 · UTF-8 bytes
//! struct_count u32 LE
//!   struct*    name (len u32 · UTF-8) · field_count u32 · field name*
//! enum_count   u32 LE
//!   enum*      name (len u32 · UTF-8) · variant_count u32 ·
//!              (variant name (len u32 · UTF-8) · arity u8)*
//! func_count   u32 LE
//!   func*      name (len u32 · UTF-8) · arity u32 · local_count u32
//!              code_len u32 · code bytes
//!              line_count u32 · (offset u32 · line u32)*
//! ```
//! No trailing bytes are permitted. The format is platform independent.

use std::fmt;

use crate::{CType, Const, EnumDef, ExternDef, Function, LineEntry, Module, StructDef, VariantDef};

pub const MAGIC: [u8; 4] = *b"BQBC";
pub const FORMAT_VERSION: u16 = 28;

const TAG_STR: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    BadMagic,
    UnsupportedVersion(u16),
    NonZeroReserved(u16),
    UnexpectedEof,
    BadConstTag(u8),
    InvalidUtf8,
    TrailingBytes,
    TooLarge(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::BadMagic => write!(f, "not a BRIQUE bytecode file (bad magic number)"),
            DecodeError::UnsupportedVersion(v) => write!(
                f,
                "unsupported bytecode format version {v} (this build reads version {FORMAT_VERSION})"
            ),
            DecodeError::NonZeroReserved(v) => write!(f, "reserved header field is non-zero ({v})"),
            DecodeError::UnexpectedEof => write!(f, "bytecode file is truncated"),
            DecodeError::BadConstTag(t) => write!(f, "unknown constant tag {t}"),
            DecodeError::InvalidUtf8 => write!(f, "string in bytecode file is not valid UTF-8"),
            DecodeError::TrailingBytes => write!(f, "unexpected data after end of bytecode"),
            DecodeError::TooLarge(what) => write!(f, "{what} exceeds the format's size limit"),
        }
    }
}

impl std::error::Error for DecodeError {}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if n > self.remaining() {
            return Err(DecodeError::UnexpectedEof);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("2 bytes"),
        ))
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    /// A count of items that each occupy at least `min_item` bytes: rejects
    /// counts that cannot possibly fit in the remaining input, so a forged
    /// header cannot trigger a huge allocation.
    fn count(&mut self, min_item: usize) -> Result<usize, DecodeError> {
        let n = self.u32()? as usize;
        if n.checked_mul(min_item)
            .is_none_or(|need| need > self.remaining())
        {
            return Err(DecodeError::UnexpectedEof);
        }
        Ok(n)
    }

    fn string(&mut self) -> Result<String, DecodeError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError::InvalidUtf8)
    }
}

impl Module {
    pub fn encode(&self) -> Result<Vec<u8>, DecodeError> {
        fn len32(n: usize, what: &'static str) -> Result<u32, DecodeError> {
            u32::try_from(n).map_err(|_| DecodeError::TooLarge(what))
        }
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.global_count.to_le_bytes());

        out.extend_from_slice(&len32(self.constants.len(), "constant pool")?.to_le_bytes());
        for c in &self.constants {
            match c {
                Const::Str(s) => {
                    out.push(TAG_STR);
                    out.extend_from_slice(&len32(s.len(), "string constant")?.to_le_bytes());
                    out.extend_from_slice(s.as_bytes());
                }
            }
        }

        out.extend_from_slice(&len32(self.structs.len(), "struct table")?.to_le_bytes());
        for d in &self.structs {
            out.extend_from_slice(&len32(d.name.len(), "struct name")?.to_le_bytes());
            out.extend_from_slice(d.name.as_bytes());
            out.extend_from_slice(&len32(d.fields.len(), "struct fields")?.to_le_bytes());
            for f in &d.fields {
                out.extend_from_slice(&len32(f.len(), "field name")?.to_le_bytes());
                out.extend_from_slice(f.as_bytes());
            }
        }

        out.extend_from_slice(&len32(self.enums.len(), "enum table")?.to_le_bytes());
        for d in &self.enums {
            out.extend_from_slice(&len32(d.name.len(), "enum name")?.to_le_bytes());
            out.extend_from_slice(d.name.as_bytes());
            out.extend_from_slice(&len32(d.variants.len(), "enum variants")?.to_le_bytes());
            for v in &d.variants {
                out.extend_from_slice(&len32(v.name.len(), "variant name")?.to_le_bytes());
                out.extend_from_slice(v.name.as_bytes());
                out.push(v.arity);
            }
        }

        out.extend_from_slice(&len32(self.externs.len(), "extern table")?.to_le_bytes());
        for x in &self.externs {
            match &x.lib {
                Some(l) => {
                    out.push(1);
                    out.extend_from_slice(&len32(l.len(), "library name")?.to_le_bytes());
                    out.extend_from_slice(l.as_bytes());
                }
                None => out.push(0),
            }
            out.extend_from_slice(&len32(x.name.len(), "extern name")?.to_le_bytes());
            out.extend_from_slice(x.name.as_bytes());
            out.push(
                u8::try_from(x.params.len())
                    .map_err(|_| DecodeError::TooLarge("extern parameters"))?,
            );
            for p in &x.params {
                out.push(p.code());
            }
            out.push(x.ret.code());
        }

        out.extend_from_slice(&len32(self.functions.len(), "function table")?.to_le_bytes());
        for f in &self.functions {
            out.extend_from_slice(&len32(f.name.len(), "function name")?.to_le_bytes());
            out.extend_from_slice(f.name.as_bytes());
            out.extend_from_slice(&f.arity.to_le_bytes());
            out.extend_from_slice(&f.local_count.to_le_bytes());
            out.extend_from_slice(&len32(f.code.len(), "function code")?.to_le_bytes());
            out.extend_from_slice(&f.code);
            out.extend_from_slice(&len32(f.lines.len(), "line table")?.to_le_bytes());
            for e in &f.lines {
                out.extend_from_slice(&e.offset.to_le_bytes());
                out.extend_from_slice(&e.line.to_le_bytes());
            }
        }
        Ok(out)
    }

    /// Parse untrusted bytes. This checks the container only; the result must
    /// still go through [`crate::verify`] before it can run.
    pub fn decode(data: &[u8]) -> Result<Module, DecodeError> {
        let mut r = Reader { data, pos: 0 };
        if r.take(4).map_err(|_| DecodeError::BadMagic)? != MAGIC {
            return Err(DecodeError::BadMagic);
        }
        let version = r.u16()?;
        if version != FORMAT_VERSION {
            return Err(DecodeError::UnsupportedVersion(version));
        }
        let reserved = r.u16()?;
        if reserved != 0 {
            return Err(DecodeError::NonZeroReserved(reserved));
        }
        let global_count = r.u32()?; // bounded by the verifier

        let nconst = r.count(5)?;
        let mut constants = Vec::with_capacity(nconst);
        for _ in 0..nconst {
            match r.u8()? {
                TAG_STR => constants.push(Const::Str(r.string()?)),
                other => return Err(DecodeError::BadConstTag(other)),
            }
        }

        let nstruct = r.count(8)?;
        let mut structs = Vec::with_capacity(nstruct);
        for _ in 0..nstruct {
            let name = r.string()?;
            let nfields = r.count(4)?;
            let mut fields = Vec::with_capacity(nfields);
            for _ in 0..nfields {
                fields.push(r.string()?);
            }
            structs.push(StructDef { name, fields });
        }

        let nenum = r.count(8)?;
        let mut enums = Vec::with_capacity(nenum);
        for _ in 0..nenum {
            let name = r.string()?;
            let nvariants = r.count(5)?;
            let mut variants = Vec::with_capacity(nvariants);
            for _ in 0..nvariants {
                variants.push(VariantDef {
                    name: r.string()?,
                    arity: r.u8()?,
                });
            }
            enums.push(EnumDef { name, variants });
        }

        let nextern = r.count(7)?;
        let mut externs = Vec::with_capacity(nextern);
        for _ in 0..nextern {
            let lib = match r.u8()? {
                0 => None,
                1 => Some(r.string()?),
                t => return Err(DecodeError::BadConstTag(t)),
            };
            let name = r.string()?;
            let np = r.u8()?;
            let mut params = Vec::with_capacity(usize::from(np));
            for _ in 0..np {
                let c = r.u8()?;
                params.push(CType::from_code(c).ok_or(DecodeError::BadConstTag(c))?);
            }
            let c = r.u8()?;
            let ret = CType::from_code(c).ok_or(DecodeError::BadConstTag(c))?;
            externs.push(ExternDef {
                lib,
                name,
                params,
                ret,
            });
        }

        let nfunc = r.count(20)?;
        let mut functions = Vec::with_capacity(nfunc);
        for _ in 0..nfunc {
            let name = r.string()?;
            let arity = r.u32()?;
            let local_count = r.u32()?;
            let code_len = r.u32()? as usize;
            let code = r.take(code_len)?.to_vec();
            let nlines = r.count(8)?;
            let mut lines = Vec::with_capacity(nlines);
            for _ in 0..nlines {
                lines.push(LineEntry {
                    offset: r.u32()?,
                    line: r.u32()?,
                });
            }
            functions.push(Function {
                name,
                arity,
                local_count,
                code,
                lines,
            });
        }
        if r.remaining() != 0 {
            return Err(DecodeError::TrailingBytes);
        }
        Ok(Module {
            global_count,
            constants,
            externs,
            structs,
            enums,
            functions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Module {
        Module {
            global_count: 3,
            externs: vec![
                ExternDef {
                    lib: None,
                    name: "abs".into(),
                    params: vec![CType::Int32],
                    ret: CType::Int32,
                },
                ExternDef {
                    lib: Some("libm.so.6".into()),
                    name: "hypot".into(),
                    params: vec![CType::Float, CType::Float],
                    ret: CType::Float,
                },
            ],
            constants: vec![Const::Str("héllo".into()), Const::Str(String::new())],
            enums: vec![crate::EnumDef {
                name: "Dé".into(),
                variants: vec![
                    crate::VariantDef {
                        name: "A".into(),
                        arity: 0,
                    },
                    crate::VariantDef {
                        name: "B".into(),
                        arity: 2,
                    },
                ],
            }],
            structs: vec![crate::StructDef {
                name: "Pointé".into(),
                fields: vec!["x".into(), "y".into()],
            }],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 2,
                code: vec![0xFF],
                lines: vec![LineEntry { offset: 0, line: 1 }],
            }],
        }
    }

    #[test]
    fn round_trip() {
        let m = sample();
        let bytes = m.encode().unwrap();
        assert_eq!(&bytes[..4], b"BQBC");
        assert_eq!(Module::decode(&bytes).unwrap(), m);
    }

    #[test]
    fn rejects_bad_header() {
        assert_eq!(Module::decode(b""), Err(DecodeError::BadMagic));
        assert_eq!(
            Module::decode(b"XXXX\x01\0\0\0"),
            Err(DecodeError::BadMagic)
        );
        let mut b = sample().encode().unwrap();
        b[4] = 99;
        assert_eq!(Module::decode(&b), Err(DecodeError::UnsupportedVersion(99)));
        let mut b = sample().encode().unwrap();
        b[6] = 1;
        assert_eq!(Module::decode(&b), Err(DecodeError::NonZeroReserved(1)));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let mut b = sample().encode().unwrap();
        b.push(0);
        assert_eq!(Module::decode(&b), Err(DecodeError::TrailingBytes));
    }

    #[test]
    fn every_truncation_is_an_error() {
        let b = sample().encode().unwrap();
        for cut in 0..b.len() {
            assert!(Module::decode(&b[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn forged_counts_do_not_allocate_or_panic() {
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes()); // no globals
        b.extend_from_slice(&u32::MAX.to_le_bytes()); // absurd constant count
        assert_eq!(Module::decode(&b), Err(DecodeError::UnexpectedEof));
    }

    #[test]
    fn rejects_invalid_utf8_and_bad_tag() {
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes()); // no globals
        b.extend_from_slice(&1u32.to_le_bytes());
        b.push(1);
        b.extend_from_slice(&1u32.to_le_bytes());
        b.push(0xFF);
        b.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(Module::decode(&b), Err(DecodeError::InvalidUtf8));

        let mut b2 = b[..16].to_vec();
        b2.push(9);
        b2.extend_from_slice(&[0; 4]);
        assert_eq!(Module::decode(&b2), Err(DecodeError::BadConstTag(9)));
    }

    #[test]
    fn mutated_bytes_never_panic() {
        let base = sample().encode().unwrap();
        for i in 0..base.len() {
            for delta in [1u8, 0x80, 0xFF] {
                let mut b = base.clone();
                b[i] = b[i].wrapping_add(delta);
                let _ = Module::decode(&b);
            }
        }
    }
}
