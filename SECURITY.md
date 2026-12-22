# Security

Use Open5250 only with trusted hosts over a protected connection. Select TLS (TLS 1.2 or newer) for direct remote use. The client validates the host certificate and hostname with the platform TLS stack and trust store, before starting Telnet. There is no fallback to plain TCP after a TLS failure. In plain TCP mode the client transmits terminal input, including passwords, unencrypted and does not check host identity; use only a trusted local endpoint or a separately secured tunnel.

Afterglow is opt-in. The client processes incoming images and PDFs in the application process. Size checks reduce resource use but do not sandbox the decoders. Leave this feature off for hosts you do not trust. A document request can include the current field value.

Treat settings, logs, screenshots and clipboard contents as private. Logs can contain connection details and diagnostic messages. Keep the configuration directory private. Never submit production data in a bug report.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting option under Security if available. Otherwise request a private contact from the maintainers without disclosing details in public. Include the affected commit or release, platform and a minimal reproduction with synthetic data.
