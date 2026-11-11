; Hooks of the Windows installer (bundle.windows.nsis.installerHooks in tauri-nsis.conf.json).
;
; The uninstaller of the Tauri template removes the "Start at login" value named after the product
; ("Inference Brain"). The app writes its own value, "InferenceBrain" (src/platform/windows/registry.rs),
; so the removal is repeated here for that name. An update keeps the value, like the template does.

; Tauri 2's install-mode page references this misspelled key even in current-user packages.
LangString choowHowToInstall 1033 "Choose how to install Inference Brain."

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "InferenceBrain"
  ${EndIf}
!macroend
