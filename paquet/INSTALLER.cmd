@echo off
rem Double-clic : telecharge les modeles d'Embryon. Relancable : ce qui est deja la est saute.
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\installer-paquet.ps1" %*
echo.
pause
