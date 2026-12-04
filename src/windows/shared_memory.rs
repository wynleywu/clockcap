use std::ffi::c_void;

pub(super) type Handle = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn MapViewOfFile(mapping: Handle, access: u32, high: u32, low: u32, len: usize) -> *const u8;
    fn UnmapViewOfFile(view: *const u8) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

const FILE_MAP_READ: u32 = 4;

pub(super) struct OwnedHandle(pub(super) Handle);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: This object owns a live Windows kernel handle.
        unsafe { CloseHandle(self.0) };
    }
}

pub(super) struct ReadMapping(OwnedHandle);

impl ReadMapping {
    pub(super) fn open(name: &str) -> std::io::Result<Self> {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        // SAFETY: The name is nul-terminated and only read access is requested.
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr()) };
        if handle.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(OwnedHandle(handle)))
        }
    }

    pub(super) fn read(&self, len: usize) -> Result<Vec<u8>, String> {
        // SAFETY: The handle is live. Windows validates that len fits the view.
        let Self(OwnedHandle(handle)) = self;
        let view = unsafe { MapViewOfFile(*handle, FILE_MAP_READ, 0, 0, len) };
        if view.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // Producers may update asynchronously. Reject an observed change during the copy.
        let copy = || {
            (0..len)
                .map(|i| unsafe { view.add(i).read_volatile() })
                .collect::<Vec<_>>()
        };
        let first = copy();
        let stable = first == copy();
        // SAFETY: view is the exact live base address returned above.
        unsafe { UnmapViewOfFile(view) };
        if stable {
            Ok(first)
        } else {
            Err("Shared memory changed during read".into())
        }
    }
}

pub(super) fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}
