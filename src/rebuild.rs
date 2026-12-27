// Copyright 2022-2024 Sean Kelleher. All rights reserved.
// Use of this source code is governed by an MIT
// licence that can be found in the LICENCE file.

use std::error::Error;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt::Debug;
use std::fs::File;
use std::io::Error as IoError;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;

use snafu::ResultExt;
use snafu::Snafu;

use crate::canon_path::AbsPath;
use crate::docker;
use crate::docker::AssertRunError;
use crate::docker::StreamRunError;
use crate::logging_process;
use crate::logging_process::CommandLogger;
use crate::logging_process::RunError;

// TODO Take `args` as `&[&OsStr]`.
pub fn rebuild_with_streaming_output(
    target_img: &str,
    cache_img: &str,
    opts: &BuildOpts,
)
    -> Result<ExitStatus, RebuildError<ExitStatus, StreamRunError>>
{
    rebuild_img(
        target_img,
        cache_img,
        strs_to_os_strings(opts.args),
        |build_args| {
            let build_result = docker::stream_run(build_args, opts.envs)?;

            Ok((build_result, build_result.success()))
        },
    )
}

// `new_build_envs` returns the environment variables that should be added when
// running `docker build`. `no_attestations` is the value of the
// `NO_ATTESTATIONS_VAR_NAME` environment variable for the current process.
//
// By default, BuildKit attaches a provenance attestation to each image, which
// can cause an image to be replaced by an unchanged rebuild. See
// `docs/provenance_attestations.md` for more details.
pub fn new_build_envs(no_attestations: Option<&OsStr>)
    -> Vec<(&'static str, &'static str)>
{
    if no_attestations.is_some() {
        return vec![];
    }

    vec![(NO_ATTESTATIONS_VAR_NAME, "1")]
}

pub const NO_ATTESTATIONS_VAR_NAME: &str = "BUILDX_NO_DEFAULT_ATTESTATIONS";

// `BuildOpts` contains the options to use when running `docker build`.
pub struct BuildOpts<'a> {
    pub args: &'a [&'a str],
    // `envs` are added to the environment variables that are inherited from
    // the current process.
    pub envs: &'a [(&'a str, &'a str)],
}

fn strs_to_os_strings(strs: &[&str]) -> Vec<OsString> {
    strs
        .iter()
        .map(OsString::from)
        .collect()
}

fn rebuild_img<F, V, E>(
    target_img: &str,
    cache_img: &str,
    args: Vec<OsString>,
    build_img: F,
)
    -> Result<V, RebuildError<V, E>>
where
    F: FnOnce(Vec<OsString>) -> Result<(V, bool), E>,
    E: Error + 'static,
    V: Clone + Debug,
{
    // An earlier rebuild may have kept `cache_img` because a container was
    // using it, so we try to remove it before its tag is reused, as it would
    // otherwise be left behind without a name. This is expected to fail if the
    // image doesn't exist or is still in use, so we ignore the exit status.
    Command::new("docker")
        .args(["rmi", cache_img])
        .output()
        .context(RemoveKeptImageFailed)?;

    // TODO Check the actual error, and return an error if `docker tag`
    // returned an unexpected error.
    let tag_result =
        Command::new("docker")
            .args(["tag", target_img, cache_img])
            .output()
            .context(TagFailed)?;

    let tag_flag = &format!("--tag={target_img}");

    // By default, Docker removes intermediate containers after a successful
    // build, but leaves them after a failed build. We use `--force-rm` to
    // remove them even if the build failed. See "Container Removal" in
    // `README.md` for more details.
    let mut build_args: Vec<OsString> =
        strs_to_os_strings(&["build", tag_flag, "--force-rm"]);

    build_args.extend(args);

    let (build_result, build_success) = build_img(build_args)
        .context(BuildNewImageFailed)?;

    // We only attempt to remove or re-tag the cached image if the initial
    // tagging succeeded.
    if tag_result.status.success() {
        if build_success {
            remove_old_img(cache_img)
                .with_context(|| RemoveOldImageFailed{
                    build_result: build_result.clone(),
                })?;
        } else {
            // TODO Investigate whether this is needed, and whether `cache_img`
            // still exists after this runs.
            docker::assert_run(["tag", cache_img, target_img])
                .with_context(|| UntagFailed{
                    build_result: build_result.clone(),
                })?;
        }
    }
    Ok(build_result)
}

// `remove_old_img` removes `img`, unless a container is using it. In that case
// `img` is kept, so that a later rebuild can remove it.
fn remove_old_img(img: &str) -> Result<(), AssertRunError> {
    let Err(err) = docker::assert_run(["rmi", img]) else {
        return Ok(());
    };

    if docker::image_is_in_use(img)? {
        return Ok(());
    }

    Err(err)
}

#[allow(clippy::enum_variant_names)]
#[derive(Debug, Snafu)]
pub enum RebuildError<T, E>
where
    E: Error + 'static
{
    #[snafu(display("Couldn't remove a kept Docker image: {}", source))]
    RemoveKeptImageFailed{source: IoError},
    #[snafu(display("Couldn't tag Docker image: {}", source))]
    TagFailed{source: IoError},
    #[snafu(display("Couldn't build a new Docker image: {}", source))]
    BuildNewImageFailed{source: E},
    #[snafu(display("Couldn't remove the old Docker image: {}", source))]
    RemoveOldImageFailed{source: AssertRunError, build_result: T},
    #[snafu(display("Couldn't replace tag on Docker: {}", source))]
    UntagFailed{source: AssertRunError, build_result: T},
}

pub enum DockerContext {
    Empty{dockerfile: File},
    Dir{path: AbsPath, dockerfile: AbsPath},
}

pub fn rebuild(
    logger: &mut dyn CommandLogger,
    target_img: &str,
    cache_img: &str,
    context: DockerContext,
    opts: &BuildOpts,
)
    -> Result<ExitStatus, RebuildError<ExitStatus, RunError>>
{
    let stdin;
    let mut args;
    match context {
        DockerContext::Empty{dockerfile} => {
            stdin = Stdio::from(dockerfile);
            args = vec![OsString::from("-")];
        },
        DockerContext::Dir{path, dockerfile} => {
            stdin = Stdio::null();

            let mut file_arg = OsString::from("--file=");
            file_arg.push(PathBuf::from(dockerfile).as_os_str());
            args = vec![file_arg, PathBuf::from(path).into_os_string()];
        },
    }

    args.extend(strs_to_os_strings(opts.args));

    rebuild_img(
        target_img,
        cache_img,
        args,
        |build_args| {
            let build_args: Vec<&OsStr> =
                build_args
                    .iter()
                    .map(OsStr::new)
                    .collect();

            let build_result = logging_process::run_with_envs(
                logger,
                OsStr::new("docker"),
                &build_args,
                opts.envs,
                stdin,
            )?;

            let success = build_result.success();

            Ok((build_result, success))
        },
    )
}
