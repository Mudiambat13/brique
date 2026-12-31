//! Executables for Windows, made without a linker.
//!
//! `brique` carries the runtime as a complete program (see the `build.rs` of
//! `brique-runtime`). The machine code of a BRIQUE program and its data are
//! added to a copy of it, as two more sections. A table in the runtime, in a
//! section of its own, says where its functions are, and has room to say where
//! the additions are.

use object::read::coff::CoffFile;
use object::read::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
use object::{pe, RelocationFlags, SectionIndex, SectionKind};

use brique_runtime::image;

type Res<T> = Result<T, String>;

fn word(b: &[u8], at: usize) -> Res<u16> {
    let b = b.get(at..at + 2).ok_or("the runtime is cut short")?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn long(b: &[u8], at: usize) -> Res<u32> {
    let b = b.get(at..at + 4).ok_or("the runtime is cut short")?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn quad(b: &[u8], at: usize) -> Res<u64> {
    Ok(u64::from(long(b, at)?) | u64::from(long(b, at + 4)?) << 32)
}

fn put(b: &mut [u8], at: usize, value: &[u8]) -> Res<()> {
    b.get_mut(at..at + value.len())
        .ok_or("the runtime is cut short")?
        .copy_from_slice(value);
    Ok(())
}

fn small(n: usize) -> Res<u32> {
    u32::try_from(n).map_err(|_| "the program is too big".to_string())
}

/// The places in the headers of the runtime that are read or changed.
struct Headers {
    /// Offset of the COFF header and of the optional header.
    coff: usize,
    optional: usize,
    base: u64,
    section_align: usize,
    file_align: usize,
    /// Offset of the first section header, and how many there are.
    table: usize,
    count: usize,
}

const SECTION_HEADER: usize = 40;

impl Headers {
    fn read(b: &[u8]) -> Res<Headers> {
        let signature = long(b, 0x3c)? as usize;
        if b.get(signature..signature + 4) != Some(b"PE\0\0") {
            return Err("the runtime is not a Windows program".into());
        }
        let coff = signature + 4;
        let optional = coff + 20;
        if word(b, optional)? != 0x20b {
            return Err("the runtime is not a 64-bit program".into());
        }
        Ok(Headers {
            coff,
            optional,
            base: quad(b, optional + 24)?,
            section_align: long(b, optional + 32)? as usize,
            file_align: long(b, optional + 36)? as usize,
            table: optional + usize::from(word(b, coff + 16)?),
            count: usize::from(word(b, coff + 2)?),
        })
    }

    /// `(name, address, size in memory, offset in the file)` of section `i`.
    fn section<'a>(&self, b: &'a [u8], i: usize) -> Res<(&'a [u8], usize, usize, usize)> {
        let at = self.table + i * SECTION_HEADER;
        let name = b.get(at..at + 8).ok_or("the runtime is cut short")?;
        Ok((
            name,
            long(b, at + 12)? as usize,
            (long(b, at + 8)? as usize).max(long(b, at + 16)? as usize),
            long(b, at + 20)? as usize,
        ))
    }

    /// Add a section with these contents and return its address.
    fn add(&mut self, b: &mut Vec<u8>, name: &[u8; 8], flags: u32, contents: &[u8]) -> Res<()> {
        let address = self.next(b)?;
        let header = self.table + self.count * SECTION_HEADER;
        let headers_end = long(b, self.optional + 60)? as usize;
        if header + SECTION_HEADER > headers_end {
            return Err("no room for one more section".into());
        }
        b.resize(b.len().next_multiple_of(self.file_align), 0);
        let offset = b.len();
        b.extend_from_slice(contents);
        b.resize(b.len().next_multiple_of(self.file_align), 0);

        let mut h = Vec::with_capacity(SECTION_HEADER);
        h.extend_from_slice(name);
        for n in [
            small(contents.len())?,
            small(address)?,
            small(b.len() - offset)?,
            small(offset)?,
            0,
            0,
            0,
            flags,
        ] {
            h.extend_from_slice(&n.to_le_bytes());
        }
        put(b, header, &h)?;
        self.count += 1;
        put(b, self.coff + 2, &(self.count as u16).to_le_bytes())?;
        let end = small(self.next(b)?)?;
        put(b, self.optional + 56, &end.to_le_bytes())?; // SizeOfImage
        put(b, self.optional + 64, &[0; 4]) // CheckSum: not used
    }

    /// The first address after all sections.
    fn next(&self, b: &[u8]) -> Res<usize> {
        let mut end = 0;
        for i in 0..self.count {
            let (_, address, size, _) = self.section(b, i)?;
            end = end.max(address + size);
        }
        Ok(end.next_multiple_of(self.section_align))
    }
}

/// Where the runtime keeps its table: offset in the file, and address.
fn find_table(b: &[u8], h: &Headers) -> Res<(usize, usize)> {
    for i in 0..h.count {
        let (name, address, _, offset) = h.section(b, i)?;
        if name == image::SECTION {
            return Ok((offset, address));
        }
    }
    Err("the runtime has no table".into())
}

/// Sections of the program, put one after the other.
#[derive(Default)]
struct Part {
    bytes: Vec<u8>,
    /// Where each section of the object file went.
    places: Vec<(SectionIndex, usize)>,
}

impl Part {
    fn place(&self, section: SectionIndex) -> Option<usize> {
        let found = self.places.iter().find(|(s, _)| *s == section);
        found.map(|(_, at)| *at)
    }
}

/// `runtime` with the code and the data of `object`.
pub fn link(runtime: &[u8], object: &[u8]) -> Res<Vec<u8>> {
    let mut out = runtime.to_vec();
    let mut h = Headers::read(&out)?;
    let (table, table_address) = find_table(&out, &h)?;
    if out.get(table..table + 16) != Some(&image::MAGIC[..]) {
        return Err("the table of the runtime is damaged".into());
    }
    if quad(&out, table + image::COUNT)? != image::NAMES.len() as u64 {
        return Err("the runtime is of another version".into());
    }

    let program = CoffFile::<&[u8]>::parse(object).map_err(|e| e.to_string())?;
    let (mut code, mut data) = (Part::default(), Part::default());
    for s in program.sections() {
        // how to unwind the stack: nothing does, a panic of the runtime aborts
        if matches!(s.name(), Ok(".pdata" | ".xdata")) {
            continue;
        }
        let part = match s.kind() {
            SectionKind::Text => &mut code,
            SectionKind::Data | SectionKind::ReadOnlyData => &mut data,
            _ => continue,
        };
        let align = usize::try_from(s.align()).unwrap_or(1).clamp(1, 4096);
        part.bytes
            .resize(part.bytes.len().next_multiple_of(align), 0);
        part.places.push((s.index(), part.bytes.len()));
        part.bytes
            .extend_from_slice(s.data().map_err(|e| e.to_string())?);
    }

    let code_address = h.next(&out)?;
    let data_address = (code_address + code.bytes.len()).next_multiple_of(h.section_align);
    let place = |section, offset: u64| {
        let at = code
            .place(section)
            .map(|p| p + code_address)
            .or_else(|| data.place(section).map(|p| p + data_address))?;
        Some(at + offset as usize)
    };
    let address = |name: &str| -> Res<usize> {
        let symbol = program.symbols().find(|s| s.name() == Ok(name));
        symbol
            .and_then(|s| place(s.section_index()?, s.address()))
            .ok_or_else(|| format!("`{name}` is not defined"))
    };

    // the calls from the code to its other functions and to the runtime
    let mut changes = Vec::new();
    for s in program.sections() {
        let Some(start) = code.place(s.index()) else {
            if data.place(s.index()).is_some() && s.relocations().next().is_some() {
                let name = s.name().unwrap_or("?");
                return Err(format!("the data in `{name}` refers to an address"));
            }
            continue;
        };
        for (offset, r) in s.relocations() {
            let RelocationTarget::Symbol(index) = r.target() else {
                return Err("unknown kind of relocation".into());
            };
            let symbol = program.symbol_by_index(index).map_err(|e| e.to_string())?;
            let name = symbol.name().map_err(|e| e.to_string())?;
            let target = match symbol.section_index() {
                Some(section) => place(section, symbol.address()),
                None => match image::NAMES.iter().position(|n| *n == name) {
                    Some(i) => {
                        let absolute = quad(&out, table + image::FUNCTIONS + i * 8)?;
                        absolute.checked_sub(h.base).map(|a| a as usize)
                    }
                    None => None,
                },
            }
            .ok_or_else(|| format!("`{name}` is not in the runtime"))?;
            // REL32_1 and so on: bytes between the address and the instruction
            // after it
            let extra = match r.flags() {
                RelocationFlags::Coff { typ }
                    if (pe::IMAGE_REL_AMD64_REL32..=pe::IMAGE_REL_AMD64_REL32_5).contains(&typ) =>
                {
                    i64::from(typ.0 - pe::IMAGE_REL_AMD64_REL32.0)
                }
                other => return Err(format!("unknown relocation {other:?} to `{name}`")),
            };
            let at = start + offset as usize;
            let there = i64::from(long(&code.bytes, at)? as i32);
            let after = (code_address + at + 4) as i64 + extra;
            let value = i32::try_from(target as i64 + there - after)
                .map_err(|_| "the program is too big".to_string())?;
            changes.push((at, value));
        }
    }
    let entry = address("brique_entry")?;
    let bytes = address("brique_program")?;
    let length = address("brique_program_length")? - data_address;
    let length = quad(&data.bytes, length)?;
    for (at, value) in changes {
        put(&mut code.bytes, at, &value.to_le_bytes())?;
    }

    for (slot, value) in [
        (image::OWN, table_address as u64),
        (image::ENTRY, entry as u64),
        (image::DATA, bytes as u64),
        (image::LENGTH, length),
    ] {
        put(&mut out, table + slot, &value.to_le_bytes())?;
    }
    h.add(
        &mut out,
        b".bqcode\0",
        (pe::IMAGE_SCN_CNT_CODE | pe::IMAGE_SCN_MEM_EXECUTE | pe::IMAGE_SCN_MEM_READ).0,
        &code.bytes,
    )?;
    h.add(
        &mut out,
        b".bqdata\0",
        (pe::IMAGE_SCN_CNT_INITIALIZED_DATA | pe::IMAGE_SCN_MEM_READ).0,
        &data.bytes,
    )?;
    Ok(out)
}
