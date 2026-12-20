@echo off
setlocal
cd /d "%~dp0"
where cargo >nul 2>&1
if errorlevel 1 (
    echo Rust is not installed or is not on PATH.
    echo Install from https://rustup.rs/ and reopen this window.
    pause
    exit /b 1
)
cargo build --release
if errorlevel 1 (
    echo Build failed. See errors above.
    pause
    exit /b 1
)
echo Built: %CD%\target\release\pulse-player.exe
pause
