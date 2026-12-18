use std::{
    collections::BTreeMap,
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr::{null, null_mut},
};
use windows_sys::Win32::System::{JobObjects::*, Performance::*};

pub(super) fn attach(child: &Child) -> io::Result<OwnedHandle> {
    // SAFETY: the unnamed job is owned exactly once. The child stays alive while its handle is borrowed.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

// WDDM dedicated allocations reported for the actual server PID. Never infer them from file size.
pub(super) fn video_memory() -> BTreeMap<u32, u64> {
    let mut out = BTreeMap::new();
    let path: Vec<_> = r"\GPU Process Memory(*)\Dedicated Usage"
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: query owns the counter. PDH writes into a suitably aligned byte buffer of the size it requested.
    unsafe {
        let (mut query, mut counter) = (null_mut(), null_mut());
        if PdhOpenQueryW(null(), 0, &mut query) != 0 {
            return out;
        }
        if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) == 0
            && PdhCollectQueryData(query) == 0
        {
            let (mut bytes, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_LARGE,
                &mut bytes,
                &mut count,
                null_mut(),
            );
            if (1..=4_194_304).contains(&bytes) {
                let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
                let ptr = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut bytes, &mut count, ptr)
                    == 0
                    && count as usize <= buf.len() * 8 / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
                {
                    for item in std::slice::from_raw_parts(ptr, count as usize) {
                        if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                            continue;
                        }
                        // szName is a NUL-terminated instance name in the returned array.
                        let name = windows_core::PCWSTR(item.szName)
                            .to_string()
                            .unwrap_or_default();
                        if let Some(pid) = name
                            .strip_prefix("pid_")
                            .and_then(|s| s.split('_').next()?.parse::<u32>().ok())
                        {
                            *out.entry(pid).or_default() +=
                                item.FmtValue.Anonymous.largeValue.max(0) as u64;
                        }
                    }
                }
            }
        }
        PdhCloseQuery(query);
    }
    out
}
