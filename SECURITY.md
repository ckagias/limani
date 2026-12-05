# Security Policy

## Supported Versions

Only the latest release gets security fixes. Make sure you're running it before reporting an issue.

| Version | Supported |
|---|---|
| 0.9.x | Yes |

## Reporting a Vulnerability

**Do not open a public GitHub issue for security vulnerabilities.**

Report it privately using the [Security tab](https://github.com/ckagias/limani/security/advisories/new) of this repository ("Report a vulnerability"), or contact the maintainer directly through GitHub.

Please include:

- A description of the vulnerability and its impact
- Steps to reproduce it, with your Windows version and Limani's version
- Any relevant logs or proof-of-concept code

## What to Expect

- We'll acknowledge your report as soon as possible
- We'll investigate and work on a fix, keeping you updated
- Once fixed, we'll credit you in the release notes unless you'd prefer to stay anonymous

## Scope

Limani runs only on your PC, without administrator rights, and makes no network connections of its own. In scope is anything that lets another program, a file or a web page use Limani to do something it otherwise couldn't, for example:

- Running a program or command through Limani that the user didn't choose
- The clipboard history reaching anywhere outside Limani: it's meant to stay in memory, never on disk or in another program
- Making Quick Look, Spotlight or a Dock stack open or run a file the user didn't ask for

Problems in Windows itself or in the previewers Quick Look uses should be reported to Microsoft. Problems in third-party crates should be reported upstream to the relevant project.
