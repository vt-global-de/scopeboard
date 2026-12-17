# Security policy

## Reporting a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/vt-global-de/scopeboard/security/advisories/new). Include the affected version, the Git mode in use, what an attacker needs to reproduce the issue and the expected impact. Keep secrets and personal data out of the report.

## Supported versions

Use the latest published release for security fixes. When using a container image, pin the version you have tested and review the release notes before upgrading.

## Running Scopeboard

Use HTTPS when hosting Scopeboard for other users. Follow the [reverse proxy guide](https://docs-scopeboard.vt-global.de/en/configuration/reverse-proxy/) and keep PostgreSQL private. In remote Git mode, give the credential access only to the planning repository and branches it needs.
