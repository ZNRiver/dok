; Modified for Dok from Terax by Crynta. See NOTICE.
; "Open in Dok" shell verbs for folders, folder backgrounds, and drives.
; HKCU matches installer currentUser scope. %V = clicked path.
; NoWorkingDirectory keeps Explorer from overriding %V (System32 on Drive).

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\Directory\shell\OpenInDok" "" "Open in Dok"
  WriteRegStr HKCU "Software\Classes\Directory\shell\OpenInDok" "Icon" '"$INSTDIR\dok.exe",0'
  WriteRegStr HKCU "Software\Classes\Directory\shell\OpenInDok" "NoWorkingDirectory" ""
  WriteRegStr HKCU "Software\Classes\Directory\shell\OpenInDok\command" "" '"$INSTDIR\dok.exe" "%V"'

  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\OpenInDok" "" "Open in Dok"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\OpenInDok" "Icon" '"$INSTDIR\dok.exe",0'
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\OpenInDok" "NoWorkingDirectory" ""
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\OpenInDok\command" "" '"$INSTDIR\dok.exe" "%V"'

  WriteRegStr HKCU "Software\Classes\Drive\shell\OpenInDok" "" "Open in Dok"
  WriteRegStr HKCU "Software\Classes\Drive\shell\OpenInDok" "Icon" '"$INSTDIR\dok.exe",0'
  WriteRegStr HKCU "Software\Classes\Drive\shell\OpenInDok" "NoWorkingDirectory" ""
  WriteRegStr HKCU "Software\Classes\Drive\shell\OpenInDok\command" "" '"$INSTDIR\dok.exe" "%V"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Classes\Directory\shell\OpenInDok"
  DeleteRegKey HKCU "Software\Classes\Directory\Background\shell\OpenInDok"
  DeleteRegKey HKCU "Software\Classes\Drive\shell\OpenInDok"
!macroend
