@echo off
rem Builds Shirei Dev as an optimized app in D:\Dev\Apps\Shirei Dev and opens it. The daily Shirei keeps running, untouched.
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\..\Publish-Portable.ps1" -Project "%~dp0.." -AppName "Shirei" -Dev -Destination "%~1"
exit /b %errorlevel%
