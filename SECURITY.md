# Security policy

Chiltuipa reads what comes from outside: tag text in music files, cover pictures, the terminal's
replies and a music server's answers. Faults that let such input do harm are security issues.

## Supported versions

| Version | Security fixes |
| --- | --- |
| Latest release | Yes |
| Earlier releases and prereleases | No: update to the latest release |

Until 1.0 only the latest release is supported. A fix is a new release; a published tag is never
changed.

## Scope

In scope:

- the `chiltuipa` program and its crate;
- the packages and archives on the releases page, their checksums and the recipes in
  `packaging/`;
- the workflows and scripts under `.github/`.

Examples: tag text or file names that make the terminal run commands or change its state, a crash
or hang from a damaged file, a write to a music file, a package that leaves files behind or
installs with wrong permissions.

Out of scope:

- Faults in Chilpa itself, in its plugins or in the music servers it talks to: report them to
  [Chilpa](https://github.com/vicrodh/chilpa) or the server's project. Chiltuipa uses only
  Chilpa's `chilpa-api` crate.
- Advisories in Chilpa's dependencies that do not affect Chiltuipa. They are tracked, not
  ignored without a reason: `deny.toml` lists each ignored advisory with the reason, and
  [docs/dependencies.md](docs/dependencies.md) says how they are removed.
- Very large libraries or files that are only slow.

## Reporting a vulnerability

Do not open a public issue. Use GitHub's private vulnerability reporting: the repository's
**Security** tab, then **Report a vulnerability**
([direct link](https://github.com/chiltuipa/chiltuipa/security/advisories/new)).

Please include the version and package, the terminal, what happens and what you expected, and
the smallest file or steps that reproduce it.

## What to expect

This is a small project. The maintainer aims to acknowledge a report within a week and to keep
the reporter informed while it is investigated. A confirmed issue is fixed in a new release and
published as a GitHub security advisory, with credit to the reporter unless they prefer
otherwise. Please leave time for a fix to be released before the issue is disclosed.
