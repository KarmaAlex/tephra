# Packaging Tephra

Each package is built on the system it is for, with that system's own tools:

| Command | Builds | Runs on |
|---|---|---|
| `make arch` | `dist/tephra-<ver>-<rel>-x86_64.pkg.tar.zst` | Arch Linux |
| `make deb` | `dist/tephra_<ver>-1_amd64.deb` | Debian, Ubuntu |
| `make windows` | `dist/tephra-<ver>-windows-x86_64.zip` | Windows |
| `make dist` | Whichever of these fits the machine | |

The targets refuse to run on another system. `make clean-dist` removes the packages and the work
folders in `target/pkg/`.

The JavaScript bundles, the default look and the UI fonts are compiled into the binary. A package adds
the WebAssembly plugins and the bundled themes (`plugins/` and `themes/`, beside `tephra.exe` or in
`/usr/share/tephra/` on Linux), a desktop entry, an icon and the licenses.

A plugin's folder may have a `THIRD-PARTY.txt` with the libraries compiled into it and their licenses,
which goes into the package with the plugin. After a change to the dependencies of the Mermaid plugin, run
`make notices` (needs Python 3); a test fails while the file is out of date.

## Continuous integration

`.github/workflows/packages.yml` builds all three packages: Arch and Debian in containers of those
systems, Windows on a Windows runner. It runs for pull requests that change the packaging, and for each
release, where `release.yml` attaches the packages to the GitHub Release. The version comes from
`Cargo.toml` and is set by release-plz ([Releases](../CONTRIBUTING.md#releases)).

To build a package for a system you don't have, open a pull request and download the package from the
run's artifacts.

## Arch Linux

```sh
sudo pacman -S --needed base-devel clang nodejs npm rustup libxcb libxkbcommon-x11 wayland fontconfig
```

```sh
make arch
```

`arch/build.sh` copies the release binary, the desktop entry, the icon and the licenses to
`target/pkg/arch/`, adds the plugins, writes the version and the checksums into a copy of `PKGBUILD`, and runs makepkg
there. Change `pkgrel` in `PKGBUILD` only to release the same version again.

Runtime dependencies, from `ldd` and from the libraries loaded while running:

| Package | For |
|---|---|
| `glibc`, `gcc-libs` | C runtime |
| `libxcb`, `libxkbcommon`, `libxkbcommon-x11` | X11 and the keyboard |
| `wayland` | Wayland client and EGL libraries (loaded while running) |
| `libglvnd`, `vulkan-icd-loader` | EGL and Vulkan (loaded while running) |
| `ttf-ibm-plex`, `ttf-dejavu` | Fallback for characters the embedded fonts lack |

Hardware rendering needs a Vulkan driver such as `vulkan-radeon`, `vulkan-intel` or `nvidia-utils`.

## Debian and Ubuntu

```sh
sudo apt install build-essential clang pkg-config dpkg-dev nodejs npm libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev
```

```sh
make deb
```

Rust comes from [rustup](https://rustup.rs).

`debian/build.sh` builds the binary and packs it. `dpkg-shlibdeps` finds the libraries it is linked to,
and the script adds the ones loaded while running (EGL, Vulkan, Wayland).

A package needs at least the glibc of the system it was built on. Releases are built on Debian 12, so
they install on Debian 12 and later, Ubuntu 22.04 and later, and their derivatives.

## Windows

A portable zip with `tephra.exe`, its `plugins` folder, the licenses and `README.txt`. It needs Windows 10 1903 or later and
a DirectX 11 GPU. The build uses the MSVC toolchain and the Windows SDK, whose `fxc.exe` compiles
GPUI's shaders, and clang for the C code in the WebAssembly plugins:

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install OpenJS.NodeJS.LTS
winget install LLVM.LLVM
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
```

The script checks for these tools first, and builds the JavaScript bundles if they are missing.
`-NoZip` builds only the exe. With GNU make installed, `make windows` runs the same script.

**Testing with Wine does not work.** The exe starts and every DLL import resolves, but GPUI's
text system needs `IDWriteFontSet::GetMatchingFonts`. That is a stub in Wine 11, so font
resolution fails for every family and the app panics before its first frame. Test on real
Windows or in a VM.

## Shared files

`tephra.desktop` (menu entry; `Exec=tephra %f`, so a launch from the menu reopens the
last vault, or shows the welcome page) and `tephra.png` (64×64 icon). The Windows icon
`crates/app/assets/tephra.ico` and `tephra.png` are generated from the logo master
`assets/tephra-logo.svg`: rasterize it, crop to the artwork and add a 5% margin, then
`magick master.png -define icon:auto-resize=256,128,64,48,32,16 crates/app/assets/tephra.ico`
and `magick master.png -resize 64x64 packaging/common/tephra.png`.
