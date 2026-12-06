#[cfg(windows)]
use std::{
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
};
#[cfg(windows)]
use windows_sys::Win32::{
    Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
    UI::{
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW, SW_SHOWNORMAL,
        },
    },
};

#[cfg(any(windows, test))]
const RELAUNCH_MARKER: &str = "--mcugl-relaunched";

#[cfg(any(windows, test))]
fn is_low_rid(rid: u32) -> bool {
    rid == 0x1000
}

#[cfg(windows)]
fn current_integrity_rid() -> Option<u32> {
    let mut token = null_mut();
    // SAFETY: The token out-parameter is writable; a successful call transfers ownership.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut size = 0;
    // SAFETY: A null buffer with length zero requests the required size.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            null_mut(),
            0,
            &mut size,
        );
    }
    if (size as usize) < size_of::<TOKEN_MANDATORY_LABEL>() {
        return None;
    }
    // Use pointer-aligned storage for TOKEN_MANDATORY_LABEL and the SID it points into.
    let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    // SAFETY: The buffer has at least size bytes and outlives all reads of the returned label.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return None;
        }
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let count = *GetSidSubAuthorityCount(sid);
        count
            .checked_sub(1)
            .map(|index| *GetSidSubAuthority(sid, index.into()))
    }
}

pub(crate) fn is_low_integrity() -> bool {
    #[cfg(windows)]
    {
        current_integrity_rid().is_some_and(is_low_rid)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(any(windows, test))]
fn relaunch_parameters(args: impl IntoIterator<Item = String>) -> String {
    let mut parameters = String::new();
    for arg in args {
        parameters.push('"');
        let mut backslashes = 0;
        for ch in arg.chars() {
            if ch == '\\' {
                backslashes += 1;
                continue;
            }
            // Only backslashes adjacent to a quote need escaping.
            let count = if ch == '"' {
                backslashes * 2 + 1
            } else {
                backslashes
            };
            parameters.extend(std::iter::repeat_n('\\', count));
            parameters.push(ch);
            backslashes = 0;
        }
        parameters.extend(std::iter::repeat_n('\\', backslashes * 2));
        parameters.push_str("\" ");
    }
    parameters.push_str(RELAUNCH_MARKER);
    parameters
}

#[cfg(windows)]
fn shell_relaunch(args: Vec<String>) -> io::Result<()> {
    let exe: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let params: Vec<u16> = relaunch_parameters(args)
        .encode_utf16()
        .chain([0])
        .collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain([0]).collect();
    // SAFETY: All provided strings are NUL-terminated and live through the call.
    let status = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            exe.as_ptr(),
            params.as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if status <= 32 {
        let error = io::Error::last_os_error();
        return Err(io::Error::other(format!(
            "ShellExecuteW returned {status} ({error})"
        )));
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn has_relaunch_marker(args: &[String]) -> bool {
    args.iter().any(|arg| arg == RELAUNCH_MARKER)
}

/// Handles a low-integrity launch before the main window is created.
pub(crate) fn prepare_startup() {
    if is_low_integrity() {
        #[cfg(windows)]
        offer_elevated_relaunch();
    }
}

#[cfg(windows)]
fn offer_elevated_relaunch() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if has_relaunch_marker(&args) {
        eprintln!("[mcugl] 重启后仍为低完整性，继续以受限权限启动");
        return;
    }

    let title: Vec<u16> = "MCUG Launcher".encode_utf16().chain([0]).collect();
    let message: Vec<u16> =
        "当前以受限权限运行，无法写入游戏目录。是否以管理员权限重新启动？（会弹出 UAC 确认）"
            .encode_utf16()
            .chain([0])
            .collect();
    // SAFETY: Both strings are NUL-terminated and there is no owner window yet.
    let answer = unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if answer == IDYES {
        match shell_relaunch(args) {
            Ok(()) => std::process::exit(0),
            Err(error) => eprintln!("[mcugl] 管理员权限重启失败，继续以受限权限启动：{error}"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_only_the_low_rid_as_low() {
        assert!(is_low_rid(0x1000));
        assert!(!is_low_rid(0));
        assert!(!is_low_rid(0x2000));
        assert!(!is_low_rid(0x3000));
    }

    #[test]
    fn recognizes_only_an_exact_relaunch_argument() {
        assert!(has_relaunch_marker(&[
            "other".into(),
            RELAUNCH_MARKER.into()
        ]));
        assert!(!has_relaunch_marker(&[]));
        assert!(!has_relaunch_marker(&[
            "--mcugl-relaunched=true".into(),
            "foo --mcugl-relaunched".into(),
        ]));
    }

    #[cfg(windows)]
    #[test]
    fn detects_integrity_from_current_process_token() {
        let rid =
            current_integrity_rid().expect("current process token should have an integrity SID");
        assert_eq!(is_low_integrity(), is_low_rid(rid));
    }

    #[cfg(not(windows))]
    #[test]
    fn is_low_integrity_is_false_outside_windows() {
        assert!(!is_low_integrity());
    }

    #[test]
    fn preserves_empty_arguments_spaces_quotes_and_backslashes() {
        let args = ["plain", "", "two words", r#"a"b"#, r#"a\"b"#, r"C:\a b\"];
        assert_eq!(
            relaunch_parameters(args.map(String::from)),
            r#""plain" "" "two words" "a\"b" "a\\\"b" "C:\a b\\" --mcugl-relaunched"#
        );
        assert_eq!(relaunch_parameters([]), RELAUNCH_MARKER);
    }
}
