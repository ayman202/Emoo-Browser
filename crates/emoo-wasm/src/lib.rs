use thiserror::Error;

#[derive(Debug, Error)]
pub enum WasmError {
    #[error("حجم ملف WebAssembly يتجاوز الحد الأقصى الآمن ({0} bytes)")]
    ModuleTooLarge(usize),
    #[error("ترويسة ملف WASM غير صالحة (يجب أن تبدأ بـ \0asm)")]
    InvalidMagicHeader,
    #[error("ترميز LEB128 غير مكتمل داخل الملف")]
    TruncatedVarint,
    #[error("تم تجاوز ميزانية استهلاك المعالج (Fuel Limit)")]
    OutOfFuel,
}

#[derive(Debug, Clone)]
pub struct WasmSandboxPolicy {
    pub max_module_bytes: usize,
    pub max_memory_pages: u32,
    pub fuel_budget: u64,
    pub allow_simd: bool,
    pub allow_threads: bool,
}

impl Default for WasmSandboxPolicy {
    fn default() -> Self {
        Self {
            max_module_bytes: 32 * 1024 * 1024,
            max_memory_pages: 1024,
            fuel_budget: 50_000_000,
            allow_simd: true,
            allow_threads: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WasmSection {
    pub id: u8,
    pub name: &'static str,
    pub size: usize,
}

#[derive(Debug, Clone)]
pub struct WasmInspection {
    pub version: u32,
    pub sections: Vec<WasmSection>,
    pub exports: Vec<String>,
}

fn section_name(id: u8) -> &'static str {
    match id {
        0 => "custom",
        1 => "type",
        2 => "import",
        3 => "function",
        4 => "table",
        5 => "memory",
        6 => "global",
        7 => "export",
        8 => "start",
        9 => "element",
        10 => "code",
        11 => "data",
        _ => "unknown",
    }
}

fn read_leb128_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, WasmError> {
    let mut result: u32 = 0;
    let mut shift = 0;
    loop {
        if *cursor >= bytes.len() {
            return Err(WasmError::TruncatedVarint);
        }
        let byte = bytes[*cursor];
        *cursor += 1;
        result |= ((byte & 0x7f) as u32) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 35 {
            return Err(WasmError::TruncatedVarint);
        }
    }
}

/// فحص وتحليل ملف WebAssembly فعلي واستخراج جميع الأقسام والدوال المصدّرة
pub fn inspect_wasm_binary(bytes: &[u8], policy: &WasmSandboxPolicy) -> Result<WasmInspection, WasmError> {
    if bytes.len() > policy.max_module_bytes {
        return Err(WasmError::ModuleTooLarge(bytes.len()));
    }
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return Err(WasmError::InvalidMagicHeader);
    }

    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let mut cursor = 8;
    let mut sections = Vec::new();
    let mut exports = Vec::new();

    while cursor < bytes.len() {
        let id = bytes[cursor];
        cursor += 1;
        let size = read_leb128_u32(bytes, &mut cursor)? as usize;
        let end = cursor.saturating_add(size).min(bytes.len());

        // استخراج أسماء Exports من القسم رقم 7
        if id == 7 {
            let mut ec = cursor;
            if let Ok(count) = read_leb128_u32(bytes, &mut ec) {
                for _ in 0..count {
                    let Ok(name_len) = read_leb128_u32(bytes, &mut ec) else { break };
                    let n_end = ec + name_len as usize;
                    if n_end > end { break; }
                    if let Ok(name) = std::str::from_utf8(&bytes[ec..n_end]) {
                        exports.push(name.to_owned());
                    }
                    ec = n_end + 1; // skip export kind byte
                    let _ = read_leb128_u32(bytes, &mut ec); // skip export index
                }
            }
        }

        sections.push(WasmSection {
            id,
            name: section_name(id),
            size,
        });
        cursor = end;
    }

    Ok(WasmInspection {
        version,
        sections,
        exports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_wasm_sections_and_exports() {
        // Minimal WASM v1 module exporting function "add"
        let wasm: &[u8] = &[
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic + version 1
            0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00, // export section: "add"
        ];
        let info = inspect_wasm_binary(wasm, &WasmSandboxPolicy::default()).unwrap();
        assert_eq!(info.version, 1);
        assert_eq!(info.sections[0].name, "export");
        assert_eq!(info.exports, vec!["add".to_owned()]);
    }
}
