; The Windows installer. Built by package.py, on any system that has makensis:
;   makensis -DVERSION=0.1.0 -DVERSION4=0.1.0.0 -DARCH=x86_64 -DTREE=dir -DOUTFILE=setup.exe wordexact.nsi
; Installs for the person who runs it and needs no administrator. /S installs without questions,
; /D=C:\path (last, without quotes) chooses the directory.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\wordexact"
!define ICON "..\icons\wordexact.ico"

Name "wordexact ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\wordexact"
InstallDirRegKey HKCU "Software\wordexact" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "wordexact ${VERSION}"

VIProductVersion "${VERSION4}"
VIAddVersionKey "ProductName" "wordexact"
VIAddVersionKey "FileDescription" "wordexact setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT OR Apache-2.0"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\wordexact.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  !if "${ARCH}" == "x86_64"
    ${IfNot} ${RunningX64}
      MessageBox MB_ICONSTOP "This is the 64-bit version. Please use the i686 setup on this computer." /SD IDOK
      Abort
    ${EndIf}
  !endif
  !if "${ARCH}" == "aarch64"
    ${IfNot} ${IsNativeARM64}
      MessageBox MB_ICONSTOP "This version is for ARM processors. Please use the x86_64 setup on this computer." /SD IDOK
      Abort
    ${EndIf}
  !endif
FunctionEnd

; A kind of document wordexact offers to open. Nothing that is already the person's choice changes.
!macro Associate EXT
  WriteRegStr HKCU "Software\Classes\${EXT}\OpenWithProgids" "wordexact.Document" ""
  WriteRegStr HKCU "Software\Classes\Applications\wordexact.exe\SupportedTypes" "${EXT}" ""
  WriteRegStr HKCU "Software\wordexact\Capabilities\FileAssociations" "${EXT}" "wordexact.Document"
!macroend
!macro Dissociate EXT
  DeleteRegValue HKCU "Software\Classes\${EXT}\OpenWithProgids" "wordexact.Document"
  DeleteRegKey /ifempty HKCU "Software\Classes\${EXT}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\${EXT}"
!macroend

Section
  SetOutPath "$INSTDIR"
  File /r "${TREE}\*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\wordexact.lnk" "$INSTDIR\wordexact.exe"

  WriteRegStr HKCU "Software\Classes\wordexact.Document" "" "WordPerfect document"
  WriteRegStr HKCU "Software\Classes\wordexact.Document\DefaultIcon" "" "$INSTDIR\wordexact.exe,0"
  WriteRegStr HKCU "Software\Classes\wordexact.Document\shell\open\command" "" '"$INSTDIR\wordexact.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\wordexact.exe\shell\open\command" "" '"$INSTDIR\wordexact.exe" "%1"'
  WriteRegStr HKCU "Software\wordexact\Capabilities" "ApplicationName" "wordexact"
  WriteRegStr HKCU "Software\wordexact\Capabilities" "ApplicationDescription" "Word processor for WordPerfect documents"
  WriteRegStr HKCU "Software\RegisteredApplications" "wordexact" "Software\wordexact\Capabilities"
  !insertmacro Associate ".wpd"
  !insertmacro Associate ".wpt"
  !insertmacro Associate ".wp"
  !insertmacro Associate ".wp5"
  !insertmacro Associate ".wp6"
  !insertmacro Associate ".frm"

  WriteRegStr HKCU "Software\wordexact" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayName" "wordexact"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\wordexact.exe"
  WriteRegStr HKCU "${KEY}" "Publisher" "The wordexact contributors"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/skgsara/wordexact"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${RefreshShellIcons}
SectionEnd

Section "Uninstall"
  ; package.py lists the files it put into the package: nothing else in the directory is removed.
  !include "${REMOVE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\wordexact.lnk"
  !insertmacro Dissociate ".wpd"
  !insertmacro Dissociate ".wpt"
  !insertmacro Dissociate ".wp"
  !insertmacro Dissociate ".wp5"
  !insertmacro Dissociate ".wp6"
  !insertmacro Dissociate ".frm"
  DeleteRegKey HKCU "Software\Classes\wordexact.Document"
  DeleteRegKey HKCU "Software\Classes\Applications\wordexact.exe"
  DeleteRegValue HKCU "Software\RegisteredApplications" "wordexact"
  DeleteRegKey HKCU "Software\wordexact"
  DeleteRegKey HKCU "${KEY}"
  ${RefreshShellIcons}
SectionEnd
