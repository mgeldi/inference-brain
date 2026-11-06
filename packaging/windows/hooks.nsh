; Hooks of the Windows installer (bundle.windows.nsis.installerHooks in tauri-nsis.conf.json).
;
; The uninstaller of the Tauri template removes the "Start at login" value named after the product
; ("Inference Brain"). The app writes its own value, "InferenceBrain" (src/platform/windows/registry.rs),
; so the removal is repeated here for that name. An update keeps the value, like the template does.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "InferenceBrain"
  ${EndIf}
!macroend
