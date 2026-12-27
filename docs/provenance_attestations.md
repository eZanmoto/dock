Provenance Attestations
=======================

About
-----

This document describes why `dock` disables provenance attestations by default
when building images, and how to enable them.

Background
----------

By default, recent versions of Docker attach a "provenance attestation" to each
image, which records details of how and when the image was built. With Docker's
containerd image store this gives an image a new ID each time that it's built,
even if nothing has changed.

`dock` replaces the old version of an image after rebuilding it, but the old
image can't be removed while a container is still using it. As such, if
attestations were enabled then running `dock run-in` while `dock shell` was
active in the same environment would leave an extra image behind, even if nothing
had changed.

Approach
--------

`dock` sets `BUILDX_NO_DEFAULT_ATTESTATIONS=1` when building images, unless this
variable is already set.

We use an environment variable instead of `--provenance=false` because it's
ignored by versions of Docker that don't support attestations, whereas the flag
causes an error.

Enabling attestations
---------------------

Attestations can still be enabled for images that will be published:

    dock rebuild ezanmoto/dock.build:v123 -- --provenance=true .
