# Changelog

## [0.9.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.8.0...v0.9.0) (2026-12-17)


### Features

* **preview:** add standalone audio bridge and Audio I/O popover ([#18](https://github.com/codenamegary/basic-sampler-vst/issues/18)) ([bd83ca6](https://github.com/codenamegary/basic-sampler-vst/commit/bd83ca611ddfe9e64575dadc08c341753c880c08))


### Bug Fixes

* **ui:** wire native VST mouse cursors across Win32, X11, and macOS ([#20](https://github.com/codenamegary/basic-sampler-vst/issues/20)) ([735315e](https://github.com/codenamegary/basic-sampler-vst/commit/735315e36d6aa5c5a44c36d4ccf5a52baa1ae0db))

## [0.8.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.7.0...v0.8.0) (2026-12-16)


### Features

* **presets:** add factory drumkit, user presets, and header preset UI ([#13](https://github.com/codenamegary/basic-sampler-vst/issues/13)) ([29ed299](https://github.com/codenamegary/basic-sampler-vst/commit/29ed29985c1c2e4749bdffffbf05471d3f7d6a13))
* **ui:** add clickable sidechain LED, recording blink LED, and help link ([#17](https://github.com/codenamegary/basic-sampler-vst/issues/17)) ([e0cdfe7](https://github.com/codenamegary/basic-sampler-vst/commit/e0cdfe7f9a2edd448b5911948a12bbbb9524a33d))


### Bug Fixes

* **win32:** trap DAW keyboard hotkeys during inline text editing ([#16](https://github.com/codenamegary/basic-sampler-vst/issues/16)) ([fb5870d](https://github.com/codenamegary/basic-sampler-vst/commit/fb5870d399c5d8b0ce860c6a34a9c7c98b15b657))

## [0.7.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.6.0...v0.7.0) (2026-12-16)


### Features

* **ui:** add inline pad renaming ([#11](https://github.com/codenamegary/basic-sampler-vst/issues/11)) ([b7947f7](https://github.com/codenamegary/basic-sampler-vst/commit/b7947f70ed000e26a15f6a5d93f4feb50c4a92dd))

## [0.6.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.5.0...v0.6.0) (2026-12-14)


### Features

* **ui:** replace framebuffer UI with custom Slint hardware design system ([#8](https://github.com/codenamegary/basic-sampler-vst/issues/8)) ([8a726b5](https://github.com/codenamegary/basic-sampler-vst/commit/8a726b59694795bacf6704c7acd7ad0b348302df))


### Continuous Integration

* share rust-cache keys across workflows and save only on main ([#10](https://github.com/codenamegary/basic-sampler-vst/issues/10)) ([d464bc4](https://github.com/codenamegary/basic-sampler-vst/commit/d464bc4eafa9c78f8e356054d13331cbdd04ee27))

## [0.5.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.4.0...v0.5.0) (2026-12-13)


### Features

* **macos:** add native NSView window backend and universal CI/release builds ([#7](https://github.com/codenamegary/basic-sampler-vst/issues/7)) ([08e0a2e](https://github.com/codenamegary/basic-sampler-vst/commit/08e0a2e256ebf404840fe383686d08930b0f7963))

## [0.4.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.3.1...v0.4.0) (2026-12-13)


### Features

* **linux:** add X11 window backend and Linux VST3 release asset ([#2](https://github.com/codenamegary/basic-sampler-vst/issues/2)) ([b8e6df6](https://github.com/codenamegary/basic-sampler-vst/commit/b8e6df693eb026231cb913f0571ba652d3d305fa))


### Bug Fixes

* **ci:** upload VST3 assets to draft release before publishing ([#3](https://github.com/codenamegary/basic-sampler-vst/issues/3)) ([608d123](https://github.com/codenamegary/basic-sampler-vst/commit/608d123e74e2c0c847be93ae4ff877fe63e33bbe))


### Miscellaneous Chores

* **ci:** Adding conventional commits. ([c7a188a](https://github.com/codenamegary/basic-sampler-vst/commit/c7a188a3272f7db88cd9b175abf6a0cd28757afd))
* **main:** release 0.3.0 ([#1](https://github.com/codenamegary/basic-sampler-vst/issues/1)) ([b8bd888](https://github.com/codenamegary/basic-sampler-vst/commit/b8bd888e6a0407527792f36c0c775d146dae2f0d))
* **main:** release 0.3.1 ([#4](https://github.com/codenamegary/basic-sampler-vst/issues/4)) ([993f7e0](https://github.com/codenamegary/basic-sampler-vst/commit/993f7e066ccc6d963d482b43ef618e272ebede3d))

## [0.3.1](https://github.com/codenamegary/basic-sampler-vst/compare/v0.3.0...v0.3.1) (2026-12-13)


### Bug Fixes

* **ci:** upload VST3 assets to draft release before publishing ([#3](https://github.com/codenamegary/basic-sampler-vst/issues/3)) ([608d123](https://github.com/codenamegary/basic-sampler-vst/commit/608d123e74e2c0c847be93ae4ff877fe63e33bbe))

## [0.3.0](https://github.com/codenamegary/basic-sampler-vst/compare/v0.2.0...v0.3.0) (2026-12-13)


### Features

* **linux:** add X11 window backend and Linux VST3 release asset ([#2](https://github.com/codenamegary/basic-sampler-vst/issues/2)) ([b8e6df6](https://github.com/codenamegary/basic-sampler-vst/commit/b8e6df693eb026231cb913f0571ba652d3d305fa))


### Miscellaneous Chores

* **ci:** Adding conventional commits. ([c7a188a](https://github.com/codenamegary/basic-sampler-vst/commit/c7a188a3272f7db88cd9b175abf6a0cd28757afd))
