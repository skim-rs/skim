//! Local IPC for `--listen` and `--remote`: a unix socket, or a named pipe on Windows.
//!
//! A name maps to the same address as `interprocess`'s `GenericNamespaced`, which skim used before:
//! an abstract socket on Linux/Android, `/tmp/<name>` on other unixes and `\\.\pipe\<name>` on Windows.
use std::io::{self, Write};

#[cfg(any(target_os = "linux", target_os = "android"))]
fn address(name: &str) -> String {
    format!("\0{name}")
}
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn address(name: &str) -> String {
    format!("/tmp/{name}")
}
#[cfg(windows)]
fn address(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// Connects to the listener called `name` and returns a blocking writer to it.
///
/// # Errors
///
/// Returns an error if no listener with this name accepts the connection, or `PermissionDenied` if the listener
/// belongs to an other user. The owner check is available on Windows, Linux, Android, and BSDs (including macOS).
pub fn connect(name: &str) -> io::Result<impl Write> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        #[cfg(target_os = "android")]
        use std::os::android::net::SocketAddrExt as _;
        #[cfg(target_os = "linux")]
        use std::os::linux::net::SocketAddrExt as _;
        use std::os::unix::net::{SocketAddr, UnixStream};
        let stream = UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)?;
        check_listener_user(&stream, nix::unistd::geteuid())?;
        Ok(stream)
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    {
        let stream = std::os::unix::net::UnixStream::connect(address(name))?;
        check_listener_user(&stream, nix::unistd::geteuid())?;
        Ok(stream)
    }
    // shortcut: no retry on ERROR_PIPE_BUSY, add a WaitNamedPipeW loop if concurrent remotes become common.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::{FILE_WRITE_DATA, READ_CONTROL, SECURITY_ANONYMOUS, SYNCHRONIZE};

        // Do not let an unverified server impersonate the client during the check.
        let pipe = std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_DATA | READ_CONTROL | SYNCHRONIZE)
            .security_qos_flags(SECURITY_ANONYMOUS)
            .open(address(name))?;
        check_pipe_owner(&pipe, current_user()?.sid())?;
        Ok(pipe)
    }
}

/// Stream of one accepted connection.
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;
/// Stream of one accepted connection.
#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeServer;

/// Async listener that accepts connections from the current user only.
#[cfg(unix)]
pub struct Listener(tokio::net::UnixListener);

#[cfg(unix)]
impl Listener {
    /// Binds the listener called `name`. Must be called from a tokio runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the address is in use or cannot be bound.
    pub fn bind(name: &str) -> io::Result<Self> {
        tokio::net::UnixListener::bind(address(name)).map(Self)
    }

    /// Waits for the next connection from the current user. Cancel safe.
    ///
    /// # Errors
    ///
    /// Returns an error if the accept fails, or `PermissionDenied` if the peer is an other user.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        let (stream, _) = self.0.accept().await?;
        check_peer_user(&stream, nix::unistd::geteuid())?;
        Ok(stream)
    }
}

#[cfg(unix)]
pub(crate) fn check_peer_user(stream: &Stream, uid: nix::unistd::Uid) -> io::Result<()> {
    // Not tokio's peer_cred on Apple: it also reads LOCAL_PEEREPID, which fails with ENOTCONN once the client has
    // closed, as `sk --remote` does right after its write. getpeereid reads the credentials saved at connect time.
    #[cfg(target_vendor = "apple")]
    let peer = nix::unistd::getpeereid(stream)?.0.as_raw();
    #[cfg(not(target_vendor = "apple"))]
    let peer = stream.peer_cred()?.uid();
    same_user(peer, uid)
}

/// Checks that the listener a client connected to belongs to `uid`.
///
/// An other user can bind the name first (abstract sockets are shared by every user of the network namespace, and
/// `/tmp` by every user), and would then receive the actions of `sk --remote`.
#[cfg(unix)]
pub(crate) fn check_listener_user(stream: &std::os::unix::net::UnixStream, uid: nix::unistd::Uid) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let peer = Some(nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::PeerCredentials)?.uid());
    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    let peer = Some(nix::unistd::getpeereid(stream)?.0.as_raw());
    // shortcut: no client-side check where nix cannot read the peer credentials (illumos, solaris, ...).
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd",
        target_os = "openbsd"
    )))]
    let peer: Option<u32> = {
        let _ = stream;
        None
    };
    peer.map_or(Ok(()), |peer| same_user(peer, uid))
}

#[cfg(unix)]
fn same_user(peer: u32, uid: nix::unistd::Uid) -> io::Result<()> {
    if peer != uid.as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "peer user ID does not match",
        ));
    }
    Ok(())
}

#[cfg(unix)]
impl Drop for Listener {
    fn drop(&mut self) {
        // Abstract sockets have no path; a socket file must go, or the next bind fails.
        if let Ok(addr) = self.0.local_addr()
            && let Some(path) = addr.as_pathname()
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(windows)]
fn check_pipe_owner(pipe: &std::fs::File, user: windows_sys::Win32::Security::PSID) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle as _;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{EqualSid, OWNER_SECURITY_INFORMATION};

    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the pipe and user SID are live. On success the descriptor owns the returned SID.
    let same_user = unsafe {
        let status = GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut descriptor,
        );
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status.cast_signed()));
        }
        let same_user = !owner.is_null() && EqualSid(owner, user) != 0;
        LocalFree(descriptor);
        same_user
    };
    if !same_user {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "pipe owner does not match the current user",
        ));
    }
    Ok(())
}

/// Async listener that accepts connections from the current user only.
#[cfg(windows)]
pub struct Listener {
    address: String,
    security: PipeSecurity,
    /// The pipe instance that waits for the next client.
    server: Stream,
}

#[cfg(windows)]
impl Listener {
    /// Binds the listener called `name`. Must be called from a tokio runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the pipe already exists or cannot be created.
    pub fn bind(name: &str) -> io::Result<Self> {
        let address = address(name);
        let security = PipeSecurity::current_user()?;
        // The first instance fails if an other process already owns the name.
        let server = security.create(&address, true)?;
        Ok(Self {
            address,
            security,
            server,
        })
    }

    /// Waits for the next connection. Cancel safe.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection or the next pipe instance fails.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        if let Err(err) = self.server.connect().await {
            // A failed instance fails every later connect at once: replace it, or the accept loop spins and no new
            // client is ever accepted.
            self.server = self.security.create(&self.address, false)?;
            return Err(err);
        }
        let next = self.security.create(&self.address, false)?;
        Ok(std::mem::replace(&mut self.server, next))
    }
}

/// Security descriptor with a DACL that gives read and write access to the current user only.
#[cfg(windows)]
struct PipeSecurity {
    descriptor: Box<windows_sys::Win32::Security::SECURITY_DESCRIPTOR>,
    acl: *mut windows_sys::Win32::Security::ACL,
    // The security descriptor borrows its owner SID from this buffer.
    owner: Box<TokenUserBuffer>,
}

// SAFETY: the descriptor and the ACL are owned and not changed after construction.
#[cfg(windows)]
unsafe impl Send for PipeSecurity {}
// SAFETY: as above.
#[cfg(windows)]
unsafe impl Sync for PipeSecurity {}

#[cfg(windows)]
impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // SAFETY: `acl` comes from `SetEntriesInAclW` and is freed only here.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.acl.cast()) };
    }
}

#[cfg(windows)]
#[repr(C)]
struct TokenUserBuffer {
    user: windows_sys::Win32::Security::TOKEN_USER,
    sid: [std::mem::MaybeUninit<u8>; windows_sys::Win32::Security::SECURITY_MAX_SID_SIZE as usize],
}

#[cfg(windows)]
impl TokenUserBuffer {
    fn sid(&self) -> windows_sys::Win32::Security::PSID {
        self.user.User.Sid
    }
}

#[cfg(windows)]
fn current_user() -> io::Result<Box<TokenUserBuffer>> {
    use std::io::Error;

    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = null_mut();
    let mut user = Box::<TokenUserBuffer>::new_uninit();
    // SAFETY: the buffers have the required size and alignment. Each successful call initializes its output.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return Err(Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut size = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            u32::try_from(size_of::<TokenUserBuffer>()).unwrap(),
            &raw mut size,
        ) == 0
        {
            return Err(Error::last_os_error());
        }
        Ok(user.assume_init())
    }
}

#[cfg(windows)]
impl PipeSecurity {
    fn current_user() -> io::Result<Self> {
        use std::io::Error;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::Security::Authorization::{
            BuildTrusteeWithSidW, EXPLICIT_ACCESS_W, SET_ACCESS, SetEntriesInAclW,
        };
        use windows_sys::Win32::Security::{
            InitializeSecurityDescriptor, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl, SetSecurityDescriptorOwner,
        };
        use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_READ, FILE_GENERIC_WRITE};
        use windows_sys::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;

        let owner = current_user()?;
        // SAFETY: the descriptor and owner SID remain live for pipe creation.
        unsafe {
            let mut entry = EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                grfAccessMode: SET_ACCESS,
                ..Default::default()
            };
            BuildTrusteeWithSidW(&raw mut entry.Trustee, owner.sid());
            let mut acl = null_mut();
            let status = SetEntriesInAclW(1, &raw const entry, null(), &raw mut acl);
            if status != ERROR_SUCCESS {
                return Err(Error::from_raw_os_error(status.cast_signed()));
            }
            // From here, `Drop` frees the ACL on every return path.
            let mut security = Self {
                descriptor: Box::new(SECURITY_DESCRIPTOR::default()),
                acl,
                owner,
            };
            let descriptor = (&raw mut *security.descriptor).cast();
            if InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION) == 0
                || SetSecurityDescriptorDacl(descriptor, 1, acl, 0) == 0
                || SetSecurityDescriptorOwner(descriptor, security.owner.sid(), 0) == 0
            {
                return Err(Error::last_os_error());
            }
            Ok(security)
        }
    }

    fn create(&self, address: &str, first: bool) -> io::Result<Stream> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap(),
            lpSecurityDescriptor: std::ptr::from_ref(&*self.descriptor).cast_mut().cast(),
            bInheritHandle: 0,
        };
        // SAFETY: `attributes` points to a valid security descriptor that lives for the whole call.
        unsafe {
            tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(first)
                .create_with_security_attributes_raw(address, (&raw mut attributes).cast())
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn remote_checks_the_pipe_owner_before_writing() {
        use std::os::windows::fs::OpenOptionsExt as _;
        use tokio::io::AsyncReadExt as _;
        use windows_sys::Win32::Security::{CreateWellKnownSid, SECURITY_MAX_SID_SIZE, WinNullSid};
        use windows_sys::Win32::Storage::FileSystem::{FILE_WRITE_DATA, READ_CONTROL, SYNCHRONIZE};

        let name = format!("skim-owner-test-{}", std::process::id());
        let mut listener = Listener::bind(&name).unwrap();
        let mut client = connect(&name).unwrap();
        let mut server = listener.accept().await.unwrap();
        client.write_all(b"test").unwrap();
        let mut data = [0; 4];
        server.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"test");

        let pipe = std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_DATA | READ_CONTROL | SYNCHRONIZE)
            .open(address(&name))
            .unwrap();
        let mut sid = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(size_of::<u32>())];
        let mut size = u32::try_from(size_of_val(&sid)).unwrap();
        let sid = sid.as_mut_ptr().cast();
        // SAFETY: the aligned buffer has enough space for a SID.
        assert_ne!(
            unsafe { CreateWellKnownSid(WinNullSid, std::ptr::null_mut(), sid, &raw mut size) },
            0
        );
        assert_eq!(
            check_pipe_owner(&pipe, sid).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
