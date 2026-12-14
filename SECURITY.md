# Security

Use Open5250 only with trusted hosts over a protected connection. The client transmits terminal input, including passwords, over plain TCP. It does not check the identity of the host. A tunnel must protect the path to the host.

Afterglow is opt-in. The client processes incoming images and PDFs in the application process. Size checks reduce resource use but do not sandbox the decoders. Leave this feature off for hosts you do not trust. A document request can include the current field value.

Treat settings, logs, screenshots and clipboard contents as private. Logs can contain connection details and diagnostic messages. Keep the configuration directory private. Never submit production data in a bug report.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting option under Security if available. Otherwise request a private contact from the maintainers without disclosing details in public. Include the affected commit or release, platform and a minimal reproduction with synthetic data.
