# CPFVC - Classic Pitch-Formant Voice Changer

[日本語](README.md) | [English](README.en.md)

CPFVC is a real-time voice changer for Windows that uses classic pitch and formant shifting.

- Supported OS: Windows 11 / Windows 10 (64-bit)
- License: MIT
- Author: scura

## Features

### Pitch and formant adjustment

Pitch and formant can each be adjusted in percent, semitones, or keys.
Both sliders and direct numeric input are supported.

### Noise reduction

Noise reduction can be applied before the pitch and formant adjustment.

### Output and recording

Audio can be sent to speakers, headphones, virtual audio devices, and so on.
The software can also record and save WAV files by itself.

### Saving settings

The settings at exit are saved to settings.json in the same folder as the exe file.
You can also save preset files whenever you like.

### Language

Japanese and English are supported.

## Download

This software is available on GitHub and BOOTH.

- [GitHub Releases](https://github.com/scuravr/cpfvc/releases)
- [BOOTH](https://scura.booth.pm/items/9264677)

## Installation and usage

1. Save the zip file and extract it.
2. Run `cpfvc.exe`.
3. Set your microphone as "Input" and your headphones as "Monitor" (the monitor can be turned on and off at any time).
4. Set the pitch and formant.

### Using with OBS

In OBS Studio 28 or later, select `cpfvc.exe` in "Application Audio Capture" to use the converted voice as a source (Windows 10 version 2004 or later).
No virtual audio device is needed when using OBS.

### Using with VRChat and other software

This software does not include a virtual audio device, so you need to install one separately, such as VB-CABLE.

The following is an example using VB-CABLE.

Note: other software can be used in the same way.

#### 1. Installing VB-CABLE

1. Download the VB-CABLE driver package for Windows (zip) from the official VB-Audio site (https://vb-audio.com/Cable/).
2. Extract the zip file, then run `VBCABLE_Setup_x64.exe` as administrator to install it.
3. Restart Windows after the installation.
4. After restarting, check in the Windows sound settings that "CABLE Input" has been added to the playback devices and "CABLE Output" to the recording devices.

Note: after installing VB-CABLE, the default audio devices may be replaced by VB-CABLE. In that case, click the speaker icon in the system tray and select your output device to restore it.

When the installation is complete, start this software.

#### 2. Setting up CPFVC

Set the devices as follows.

* Input: your microphone
* Monitor: your headphones
* Send: CABLE Input

When you click "Start" in this state, the converted voice is sent to your headphones and to CABLE Input of the virtual audio device.

#### 3. Setting up VRChat

Open the audio settings in VRChat and set the input device to "CABLE Output".

#### If the monitor sound in your headphones is delayed and hard to listen to

You can turn the monitor on and off at any time with "Monitor: On / Monitor: Off" to the right of the "Start" button.

### Uninstalling

Delete the folder of this software.

## Technology

* Pitch and formant: [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch)
* Noise reduction: [RNNoise](https://github.com/xiph/rnnoise) v0.2
* Audio input and output: WASAPI (shared mode)

The GUI uses standard Windows controls.
Internal processing is done at 48 kHz, mono.
Voice conversion has a delay of around 0.1 seconds (about the same as other pitch/formant voice changers of this type).

## Building from source

Building from source requires Rust (stable) and, on Windows, the Visual Studio C++ build tools.

```
cargo build --release -p cpfvc-app
```

Running the command above creates `target/release/cpfvc.exe`.

The signal processing parts (`crates/cpfvc-dsp`, `crates/cpfvc-audio`) do not depend on the OS, so they can also be used on Linux.

```
cargo test --workspace
```

| Folder | Contents |
|---|---|
| `crates/cpfvc-dsp` | Signal processing core (includes RNNoise and Signalsmith Stretch) |
| `crates/cpfvc-audio` | Real-time processing path, recording, WASAPI input and output |
| `crates/cpfvc-app` | The application with the GUI (`cpfvc.exe`) |
| `crates/cpfvc-cli` | Commands for converting WAV files and testing (for development) |
| `eval` | Scripts that check the pitch and formant conversion numerically (for development) |

## License

MIT License ([LICENSE](LICENSE)).

The licenses of the third-party software included in CPFVC (RNNoise, Signalsmith Stretch, Rust libraries, etc.) are listed in `THIRD_PARTY_LICENSES.txt` in the zip.
`THIRD_PARTY_LICENSES.txt` is not included in the repository; it is created by running `sh scripts/third_party_licenses.sh`.
