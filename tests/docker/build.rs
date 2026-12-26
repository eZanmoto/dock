// Copyright 2022-2024 Sean Kelleher. All rights reserved.
// Use of this source code is governed by an MIT
// licence that can be found in the LICENCE file.

use regex::Regex;

use crate::line_matcher::AssertError;
use crate::line_matcher::LineMatcher;

#[derive(Debug)]
pub struct DockerBuild {
    tagged_name: String,
    img_id: String,
}

impl DockerBuild {
    // `parse_from_stderr` returns `Ok(None)` if the build parsed from `stderr`
    // was unsuccessful.
    //
    // NOTE This parse depends on the specific STDERR returned by the Docker
    // client. This parse is able to handle the output of `Docker Engine -
    // Community` version `29.10.2`, using either the containerd image store
    // ("exporting manifest") or the legacy image store ("writing image").
    pub fn parse_from_stderr(lines: &mut LineMatcher)
        -> Result<Option<DockerBuild>, AssertError>
    {
        let img_id_re = Regex::new(concat!(
            r"#[0-9]+ (?:writing image|exporting manifest(?: list)?)",
            r" sha256:([a-z0-9]+)",
        ))
            .expect("couldn't construct image ID matcher");

        let tagged_name_re =
            Regex::new(r"#[0-9]+ naming to docker.io/([^ ]+)")
                .expect("couldn't construct image name matcher");

        // If a manifest list is exported then it's exported after the
        // manifests that it contains, and its ID is the ID of the image, so we
        // use the last ID that's found before the image is named.
        let mut img_id = None;
        loop {
            let line =
                if let Some(line) = lines.peek() {
                    line
                } else {
                    return Err(AssertError::UnexpectedEof);
                };

            // The following marker indicates that a command run in a layer
            // returned non-zero and so the overall build failed.
            if *line == "------" {
                return Ok(None);
            }

            if let Some(cap) = img_id_re.captures(line) {
                img_id = Some(cap[1].to_string());
            }

            if let Some(cap) = tagged_name_re.captures(line) {
                let tagged_name = cap[1].to_string();
                let img_id = img_id
                    .expect("image was named before its ID was output");

                return Ok(Some(DockerBuild{tagged_name, img_id}));
            }

            lines.next_line();
        }
    }

    pub fn tagged_name(&self) -> &str {
        &self.tagged_name
    }

    pub fn img_id(&self) -> &str {
        &self.img_id
    }
}
