CPFVC - Classic Pitch-Formant Voice Changer
============================================

A real-time voice changer for Windows based on classic pitch and formant shifting (no AI).
It processes noise suppression -> pitch -> formant, and can record the converted voice to WAV
inside the app while you listen to it.

Author: scura
License: MIT (LICENSE.txt)
Source code: https://github.com/scuravr/cpfvc


Requirements
------------
- Windows 10 / Windows 11 (64-bit)
- No installation. No drivers or virtual audio devices are installed.


Getting started
---------------
1. Extract the zip to any folder you can write to (e.g. under Documents).
2. Run cpfvc.exe.
   If "Windows protected your PC" appears, choose "More info" -> "Run anyway".
   (It appears because the program is not code-signed.)
3. Choose your microphone as Input and your headphones as Monitor, then press Start.
4. Adjust Pitch and Formant. The unit can be %, semitones or keys.
   The bundled preset "女声 178%・120%" uses pitch 178% and formant 120%.


Recording
---------
Press Record to save the converted voice to WAV. By default, files are saved in the
"recordings" folder next to cpfvc.exe.

- cpfvc-<date-time>.wav            converted voice
- cpfvc-<date-time>_original.wav   original voice (when "Also save the original voice" is checked; off by default)
- cpfvc-<date-time>.json           settings at the start of the recording (same format as presets;
                                   put it in the presets folder to load it)

With the original voice saved, you can convert it again later with other settings
(File -> Convert File). If you do not change the settings while recording, converting the
original voice with the same settings gives exactly the same result as the converted recording.


Using with OBS
--------------
In OBS Studio 28 or later, add "Application Audio Capture" and select cpfvc.exe
(Windows 10 version 2004 or later). No virtual audio device is needed.
To send your voice to OBS without hearing it yourself, turn Monitor off and choose an unused
output (such as HDMI) as Send.


Using with VRChat, Discord, etc.
--------------------------------
CPFVC does not create a virtual microphone. Install the virtual audio cable "VB-CABLE"
(VB-Audio, donationware) yourself.

1. Download VB-CABLE from https://vb-audio.com/Cable/ and extract the zip.
   Right-click VBCABLE_Setup_x64.exe, choose "Run as administrator", press "Install Driver",
   and restart Windows.
   (After installation, Windows may switch its default devices to VB-CABLE. If so, change them
    back to your usual headphones and microphone in Settings -> System -> Sound.)
2. In CPFVC, choose your microphone as Input, your headphones as Monitor, and "CABLE Input"
   as Send, then press Start.
3. In VRChat's microphone setting, or in Discord's Voice & Video "Input Device", choose
   "CABLE Output".

- To send your voice without hearing it yourself, turn the monitor off with the
  "Monitor: On" button.
- While CPFVC is stopped, CABLE Output is silent. When you are not using CPFVC, switch the
  microphone back to your usual one.
- To remove VB-CABLE, run VBCABLE_Setup_x64.exe as administrator, press "Remove Driver",
  and restart Windows.

Details (in Japanese): https://github.com/scuravr/cpfvc/blob/main/docs/vb-cable.md


Settings and removal
--------------------
Settings (settings.json) and presets (the presets folder) are saved next to cpfvc.exe.
Nothing is written to the registry. To remove CPFVC, just delete the folder.
(Windows may keep its own per-app volume settings for the volume mixer and the history of
file dialogs.)

If cpfvc.exe is placed in a folder you cannot write to (such as Program Files), it runs
without saving settings.


Files
-----
- cpfvc.exe                  the application
- presets\                   presets
- README_ja.txt / README_en.txt
- LICENSE.txt                license of CPFVC (MIT)
- THIRD_PARTY_LICENSES.txt   licenses of third-party software included in CPFVC
