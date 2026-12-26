# Security

AgentUp runs other programs that replace executables, so please report vulnerabilities privately.
Once this repository is public and GitHub private vulnerability reporting is enabled, use the
repository’s **Security** tab and **Report a vulnerability**. Do not put exploit details,
credentials, private logs or personal paths in public issues. Private reporting must be verified
as available before public release; there is no separate security email address announced.

## What is trusted

- The vendor's own updater, once the file passes the signature check.
- Windows: `powershell.exe`, `taskkill.exe`, `curl.exe` and `schtasks.exe` from `System32`.
- The user account. Anyone who can write to your profile can already do more than this tool.

## Known gaps

- The signature is checked and then the file is run; a process with write access to your profile
  could swap it in between.
- The signer is matched by certificate common name on a chain Windows reports as valid.
- Version pointers are trusted over HTTPS; a false one can only block or delay, since the
  installed result must still be signed by the vendor and match it.
- Saved rollback copies are compared byte for byte but live in your profile.
