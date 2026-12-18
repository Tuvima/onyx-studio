# Security policy

Onyx Studio downloads and runs software on your computer, so security reports are taken seriously.

## Report a vulnerability

Please report security problems privately through [GitHub's private vulnerability reporting](https://github.com/Tuvima/onyx-studio/security/advisories/new). Do not open a public issue.

Include what you found, how to reproduce it, and what an attacker could do with it. We aim to reply within 7 days.

## What is in scope

- How Onyx Studio downloads, verifies and unpacks Basalt releases and models
- How it starts and stops Basalt and other programs
- What it exposes on the network (by default, only `127.0.0.1`)
- How it stores settings, conversations and cloud API keys
- What it sends to cloud providers you connect

Problems in Basalt itself should be reported to the [Basalt project](https://github.com/jesdga95/basalt). Problems in a model's behaviour should go to that model's publisher.

## Supported versions

Onyx Studio is not released yet. Once it is, only the latest release receives security fixes.
