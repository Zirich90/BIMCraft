@echo off
setlocal DisableDelayedExpansion
set "dest=%APPDATA%\BIMCraft\plugins"
if defined BIMCRAFT_FAVORITES for %%F in ("%BIMCRAFT_FAVORITES%") do set "dest=%%~dpFplugins"
if defined BIMCRAFT_PLUGINS set "dest=%BIMCRAFT_PLUGINS%"
robocopy "%~dp0smp" "%dest%" plugin.json *.wasm /S /R:2 /W:1 /IS /IT /NJH /NJS
if errorlevel 8 exit /b 1
echo SMP installed in "%dest%".
exit /b 0
