@echo off
setlocal
cd /d "%~dp0"
if exist "%~dp0tiktok-rust-lite.exe" (
    start "" "%~dp0tiktok-rust-lite.exe"
) else if exist "%~dp0target\release\tiktok-rust-lite.exe" (
    start "" "%~dp0target\release\tiktok-rust-lite.exe"
) else if exist "%~dp0tiktok-studio-lite.exe" (
    start "" "%~dp0tiktok-studio-lite.exe"
) else (
    start "" "%~dp0target\release\tiktok-studio-lite.exe"
)
