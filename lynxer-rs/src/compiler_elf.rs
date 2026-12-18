use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub struct ElfWriteResult {
    pub ok: bool,
    pub error: String,
}

fn put16(b: &mut [u8], off: usize, v: u16) {
    b[off] = (v & 0xff) as u8;
    b[off + 1] = ((v >> 8) & 0xff) as u8;
}
fn put32(b: &mut [u8], off: usize, v: u32) {
    for i in 0..4 {
        b[off + i] = ((v >> (8 * i)) & 0xff) as u8;
    }
}
fn put64(b: &mut [u8], off: usize, v: u64) {
    for i in 0..8 {
        b[off + i] = ((v >> (8 * i)) & 0xff) as u8;
    }
}

pub fn write_elf64_executable(
    output_path: &str,
    machine: u16,
    code: &[u8],
    entry_offset: u64,
    rodata: &[u8],
) -> ElfWriteResult {
    if code.is_empty() {
        return ElfWriteResult {
            ok: false,
            error: "native compiler: empty code segment".into(),
        };
    }
    let ehsize: u64 = 64;
    let phentsize: u64 = 56;
    let phnum: u64 = 1;
    let headers_size = ehsize + phentsize * phnum;
    let align_up = |v: u64, a: u64| (v + a - 1) & !(a - 1);
    let code_file_off = align_up(headers_size, 16);
    let kbase: u64 = 0x400000;
    let code_addr = kbase + code_file_off;
    let rodata_file_off = align_up(code_file_off + code.len() as u64, 16);
    let file_size = if rodata.is_empty() {
        code_file_off + code.len() as u64
    } else {
        rodata_file_off + rodata.len() as u64
    };
    let mut out = vec![0u8; file_size as usize];
    out[0] = 0x7f;
    out[1] = b'E';
    out[2] = b'L';
    out[3] = b'F';
    out[4] = 2;
    out[5] = 1;
    out[6] = 1;
    out[7] = 0;
    put16(&mut out, 16, 2); // ET_EXEC
    put16(&mut out, 18, machine);
    put32(&mut out, 20, 1);
    put64(&mut out, 24, code_addr + entry_offset);
    put64(&mut out, 32, ehsize);
    put64(&mut out, 40, 0);
    put32(&mut out, 48, 0);
    put16(&mut out, 52, ehsize as u16);
    put16(&mut out, 54, phentsize as u16);
    put16(&mut out, 56, phnum as u16);
    put16(&mut out, 58, 0);
    put16(&mut out, 60, 0);
    put16(&mut out, 62, 0);
    // PHDR
    let p = ehsize as usize;
    put32(&mut out, p, 1); // PT_LOAD
    put32(&mut out, p + 4, 5); // R|X
    put64(&mut out, p + 8, 0);
    put64(&mut out, p + 16, kbase);
    put64(&mut out, p + 24, kbase);
    put64(&mut out, p + 32, file_size);
    put64(&mut out, p + 40, file_size);
    put64(&mut out, p + 48, 0x1000);

    out[code_file_off as usize..code_file_off as usize + code.len()].copy_from_slice(code);
    if !rodata.is_empty() {
        out[rodata_file_off as usize..rodata_file_off as usize + rodata.len()]
            .copy_from_slice(rodata);
    }
    if let Err(e) = fs::write(output_path, &out) {
        return ElfWriteResult {
            ok: false,
            error: format!("native compiler: cannot write '{}': {}", output_path, e),
        };
    }
    #[cfg(unix)]
    {
        let _ = fs::set_permissions(output_path, fs::Permissions::from_mode(0o755));
    }
    ElfWriteResult {
        ok: true,
        error: String::new(),
    }
}
