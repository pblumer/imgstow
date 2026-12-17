# Security policy

imgstow is pre-release software (milestone M0). It is not yet suitable for exposing to
a network: the API only listens on loopback addresses by design.

## Reporting a vulnerability

Please do not open a public issue. Contact the repository owner privately on GitHub.
Private vulnerability reporting will be enabled when the repository becomes public.
Include the affected version or commit, steps to reproduce and the impact. There is no
formal response time yet.

## Scope and design

- Threat model: [docs/security/threat-model.md](docs/security/threat-model.md)
- Local API security: [ADR 0006](docs/adr/0006-local-api-security.md)
- Media decoders as subprocesses: [ADR 0003](docs/adr/0003-native-media-tools-as-subprocesses.md)
- Dependency and license policy: [ADR 0009](docs/adr/0009-dependency-and-license-policy.md)

Originals in referenced folders are never written or deleted by imgstow. If you find a
way to make imgstow modify an original, that is a critical issue.
