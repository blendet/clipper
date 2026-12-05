; Extra steps for the Clipper installer (Tauri NSIS hooks).
; The recorder runs in the tray all the time, so it has to be closed before its files
; can be replaced or removed, and started again after installing.

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM clipper-recorder.exe'
  nsExec::Exec 'taskkill /F /IM clipper-library.exe'
  Sleep 600
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; The recorder adds itself to "start with Windows" when it starts.
  Exec '"$INSTDIR\clipper-recorder.exe"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /F /IM clipper-recorder.exe'
  nsExec::Exec 'taskkill /F /IM clipper-library.exe'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Clipper"
  Sleep 600
!macroend
