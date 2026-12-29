@echo off
rem Double-clic : ouvre la fenêtre de discussion d'Embryon.
if not exist "%~dp0target\release\embryon-fenetre.exe" (
  echo Embryon n'est pas encore installe : lance d'abord INSTALLER.cmd.
  pause
  exit /b 1
)
rem Mode portable : si le dossier "donnees" existe, tout Embryon reste dans ce dossier
rem (donnees, fichiers temporaires, Rust, FFmpeg).
call "%~dp0scripts\windows\portable.cmd"
rem DLL de la voix a cote de l'executable, si elles n'y sont pas encore.
if not exist "%~dp0target\release\sherpa-onnx-c-api.dll" powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\fenetre.ps1"
start "" "%~dp0target\release\embryon-fenetre.exe"
rem Listes des Shields rafraichies en arriere-plan : la fenetre ne les attend pas.
start "" /min powershell -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File "%~dp0scripts\windows\filtres.ps1"
