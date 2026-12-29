//! Raw PCM endpoints. Unix pipes use readiness-based IO so a silent recorder
//! or a paused player never leaves a blocking standard IO worker behind.
use super::Options;
use std::{fs::File, io, path::Path};
use tokio::io::{AsyncRead, AsyncWrite};

pub(super) type Devices = (
    Box<dyn AsyncRead + Send + Unpin>,
    Box<dyn AsyncWrite + Send + Unpin>,
);

pub(super) fn open(options: &Options) -> io::Result<Devices> {
    let input = if options.input == Path::new("-") {
        redirected(true)?
    } else {
        if !options.input.metadata()?.is_file() {
            return Err(io::Error::other(
                "use a regular file or pipe input through stdin",
            ));
        }
        File::open(&options.input)?
    };
    let source: Box<dyn AsyncRead + Send + Unpin> = if input.metadata()?.is_file() {
        Box::new(tokio::fs::File::from_std(input))
    } else {
        #[cfg(unix)]
        {
            Box::new(tokio::net::unix::pipe::Receiver::from_file(input)?)
        }
        #[cfg(not(unix))]
        return Err(io::Error::other("use a regular input file"));
    };

    let output = if options.output == Path::new("-") {
        redirected(false)?
    } else {
        let mut file = File::options();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
        file.create_new(true).write(true).open(&options.output)?
    };
    let sink: Box<dyn AsyncWrite + Send + Unpin> = if output.metadata()?.is_file() {
        Box::new(tokio::fs::File::from_std(output))
    } else {
        #[cfg(unix)]
        {
            Box::new(tokio::net::unix::pipe::Sender::from_file(output)?)
        }
        #[cfg(not(unix))]
        return Err(io::Error::other("use a new regular output file"));
    };
    Ok((source, sink))
}

#[cfg(unix)]
fn redirected(input: bool) -> io::Result<File> {
    use std::os::fd::AsFd;
    let fd = if input {
        io::stdin().as_fd().try_clone_to_owned()?
    } else {
        io::stdout().as_fd().try_clone_to_owned()?
    };
    Ok(fd.into())
}

#[cfg(windows)]
fn redirected(input: bool) -> io::Result<File> {
    use std::os::windows::io::AsHandle;
    let handle = if input {
        io::stdin().as_handle().try_clone_to_owned()?
    } else {
        io::stdout().as_handle().try_clone_to_owned()?
    };
    Ok(handle.into())
}

#[cfg(not(any(unix, windows)))]
fn redirected(_: bool) -> io::Result<File> {
    Err(io::Error::other("use --input FILE and --output FILE"))
}
