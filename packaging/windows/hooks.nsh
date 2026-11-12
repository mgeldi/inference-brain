; Hooks of the Windows installer (bundle.windows.nsis.installerHooks in tauri-nsis.conf.json).
;
; The uninstaller of the Tauri template removes the "Start at login" value named after the product
; ("Inference Brain"). The app writes its own value, "InferenceBrain" (src/platform/windows/registry.rs),
; so the removal is repeated here for that name. An update keeps the value, like the template does.
;
; Strings are per language: 1033 English, 1031 German (bundle.windows.nsis.languages). This file is
; included before the language files, so the numeric ids stand where LANG_* are not defined yet.

; Tauri 2's install-mode page references this misspelled key even in current-user packages.
LangString choowHowToInstall 1033 "Choose how to install Inference Brain."
LangString choowHowToInstall 1031 "Wählen Sie, wie Inference Brain installiert wird."

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "InferenceBrain"
  ${EndIf}
!macroend
