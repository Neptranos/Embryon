@echo off
rem Mode portable : si le dossier "donnees" existe a la racine, tout Embryon reste dedans.
rem Appele (call) par EMBRYON.cmd avant de lancer la fenetre. Memes chemins que portable.ps1 :
rem les variables posees par PowerShell ne remontent pas jusqu'a la fenetre.
if not exist "%~dp0..\..\donnees\" exit /b 0
for %%D in ("%~dp0..\..\donnees") do set "EMBRYON_DONNEES=%%~fD"
set "EMBRYON_HOME=%EMBRYON_DONNEES%"
rem Fichiers temporaires (videos jointes, navigateur, compilations) : jamais sur C:.
if not exist "%EMBRYON_DONNEES%\tmp\" mkdir "%EMBRYON_DONNEES%\tmp"
set "TEMP=%EMBRYON_DONNEES%\tmp"
set "TMP=%EMBRYON_DONNEES%\tmp"
rem Rust et FFmpeg installes dans donnees\outils.
if exist "%EMBRYON_DONNEES%\outils\cargo\bin\rustc.exe" (
  set "CARGO_HOME=%EMBRYON_DONNEES%\outils\cargo"
  set "RUSTUP_HOME=%EMBRYON_DONNEES%\outils\rustup"
)
set "PATH=%EMBRYON_DONNEES%\outils\ffmpeg\bin;%EMBRYON_DONNEES%\outils\cargo\bin;%PATH%"
exit /b 0
