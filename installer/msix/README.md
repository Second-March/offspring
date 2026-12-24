# The Windows 11 right-click menu packages

The top-level Windows 11 menu (the one that opens _without_ "Show more
options") only takes entries from apps with a package identity. Offspring is a
classic app from an Inno Setup installer, so it gets that identity from three
small "sparse" MSIX packages. Each holds a manifest and three icons, nothing
else: `offspring.exe` and the shell-extension DLL stay in the install folder.

| File | Menu entry |
| --- | --- |
| `OffspringShellExt.msix` | Offspring |
| `OffspringShellExt.Presets.msix` | Offspring Presets (split layout) |
| `OffspringShellExt.Tools.msix` | Offspring Tools (split layout) |

The installer puts all three in the install folder. Switching the menu on in
Settings registers the ones the layout needs, for that user, without admin
rights (`src-tauri/src/integration/modern_menu.rs`).

## Signed once, not per release

`signed/` holds the packages exactly as they ship. They are signed with the
SSL.com certificate, timestamped, and stay valid after it expires. Because
nothing in them depends on the Offspring version, a release doesn't sign or
rebuild them: `build-msix.ps1` checks that they still match
`AppxManifest.xml` and the icons, and that the signature is good.

Sign again only when that check says they have changed:

1. Raise `Version` in `AppxManifest.xml`. Windows refuses two different
   packages with the same version.
2. Switch the certificate's **malware blocker** off on its SSL.com order page,
   under Signing credentials. With it on, SSL.com only signs what it has scanned,
   and it [can't scan MSIX files](https://www.ssl.com/guide/how-to-use-pre-signing-malware-scan-with-ssl-com-esigner/)
   yet ("hash needs to be scanned first").
3. Run the **Sign menu packages** workflow (`sign-menu.yml`) on the branch. It
   spends three signatures of the shared eSigner plan.
4. Switch the malware blocker back on. The certificate is shared with the other
   Second March apps, and it protects them too.
5. Put the files from its `menu-packages` artifact in `signed/` and commit them.

**A renewed certificate doesn't call for this by itself.** But if its subject
differs (company name, city, country), then the next time you do sign,
`Publisher` in the manifest and `PUBLISHER` in `modern_menu.rs` have to follow,
and that is a new package identity: read the next section first.

## Publisher is part of the identity

Windows identifies a package by `Name` + `Publisher`, and `Publisher` must be
the certificate's exact subject. Change it and Windows sees another package,
which does _not_ replace the old one. With both registered, the Offspring entry
opens onto two more Offspring entries. So
`modern_menu::sync` removes every Offspring package that isn't from the current
`PUBLISHER` before it registers anything.

That already happened once: up to 0.5.5 the publisher was `CN=Second March`, a
certificate we made ourselves.

## Why not a certificate of our own

Windows only registers a package signed with a private certificate if that
certificate is in `LocalMachine\TrustedPeople`, which takes admin rights. From
0.4.4 to 0.5.5 we put it in `CurrentUser\TrustedPeople`, and the menu could not
be switched on on any clean PC: `0x800B0109`, with or without developer mode, on
Windows 11 24H2 and 25H2 and on Server 2022 and 2025. (Microsoft's page on
packages with external location says `CurrentUser` is enough. It isn't.) It
looked fine on our own PCs because older, per-machine installs had left the
certificate in `LocalMachine`.

**So test on a clean Windows**, never on a development PC. `check.yml` registers
the three packages on a fresh runner for every pull request
(`test-register.ps1`).

## The CLSIDs

They appear in `build-msix.ps1` (`$variants`) and in `shell-ext/src/lib.rs`
(`ROOT_CLSID`, `PRESETS_ROOT_CLSID`, `TOOLS_ROOT_CLSID`). Change one, change
both.

## Why sparse and not a full MSIX

Moving to a full MSIX would mean users can't pick their install path, can't use
portable-style configs, and the update story would go through the Store model
instead of GitHub Releases. Sparse gives us the menu without any of that.
