/*
 * FreeFlix.exe — native Windows launcher (no console window).
 *
 * The app IS WezTerm: this tiny GUI-subsystem binary only starts the WezTerm
 * shipped next to it with FreeFlix's config (which runs freeflix-engine.exe inside the
 * terminal). That gives Windows a real double-clickable .exe with the FreeFlix
 * icon, without a console flash and without a Python interpreter in front —
 * wezterm-gui.exe stays the window the user sees.
 *
 * Build (CI):  cl /nologo /O2 /MT /SUBSYSTEM:WINDOWS windows-launcher.c /link /OUT:FreeFlix.exe
 * then stamp the icon with rcedit.
 */

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>

#pragma comment(lib, "user32.lib")

static void dir_of_self(wchar_t *out, DWORD size)
{
    DWORD n = GetModuleFileNameW(NULL, out, size);
    if (n == 0 || n >= size) {
        out[0] = L'\0';
        return;
    }
    for (DWORD i = n; i > 0; --i) {
        if (out[i - 1] == L'\\' || out[i - 1] == L'/') {
            out[i - 1] = L'\0';
            return;
        }
    }
    out[0] = L'\0';
}

/* GUI entry point: /SUBSYSTEM:WINDOWS links the WinMain family. Using
 * `wmain` here was the trap: the linker then looked for wWinMain and the
 * launcher silently fell back to the .lnk (or never built at all). */
int WINAPI wWinMain(HINSTANCE hInstance, HINSTANCE hPrevInstance,
                    PWSTR lpCmdLine, int nCmdShow)
{
    (void)hInstance;
    (void)hPrevInstance;
    (void)lpCmdLine;
    (void)nCmdShow;
    wchar_t dir[MAX_PATH];
    dir_of_self(dir, MAX_PATH);
    if (!dir[0]) {
        return 1;
    }

    wchar_t exe[MAX_PATH], cfg[MAX_PATH], engine[MAX_PATH], cmd[5 * MAX_PATH];
    /* Prefer the GUI binary: Windows then sees WezTerm as the process, so no
     * console is ever created (wezterm.exe is a console binary). */
    _snwprintf(exe, MAX_PATH, L"%ls\\wezterm\\wezterm-gui.exe", dir);
    if (GetFileAttributesW(exe) == INVALID_FILE_ATTRIBUTES) {
        _snwprintf(exe, MAX_PATH, L"%ls\\wezterm\\wezterm.exe", dir);
    }
    _snwprintf(cfg, MAX_PATH, L"%ls\\wezterm-freeflix.lua", dir);
    /* Prefer an engine-only update (installed by the app, per-user) over the
     * engine bundled by the installer. */
    _snwprintf(engine, MAX_PATH, L"%ls\\engine\\freeflix-engine.exe", dir);
    if (GetFileAttributesW(engine) == INVALID_FILE_ATTRIBUTES) {
        _snwprintf(engine, MAX_PATH, L"%ls\\freeflix-engine.exe", dir);
    }

    if (GetFileAttributesW(exe) == INVALID_FILE_ATTRIBUTES) {
        MessageBoxW(NULL,
            L"WezTerm is missing from this installation.\n\n"
            L"Reinstall FreeFlix (the installer contains WezTerm).",
            L"FreeFlix", MB_ICONERROR | MB_OK);
        return 1;
    }
    if (GetFileAttributesW(cfg) == INVALID_FILE_ATTRIBUTES) {
        cfg[0] = L'\0';
    }

    /* --config-file is a GLOBAL option: it MUST come before `start`
     * (`wezterm start --config-file x` fails with "unexpected argument").
     * The engine path is passed explicitly so the working directory and
     * default_prog can never decide what runs. */
    if (cfg[0]) {
        _snwprintf(cmd, 5 * MAX_PATH,
                   L"\"%ls\" --config-file \"%ls\" start --always-new-process -- \"%ls\"",
                   exe, cfg, engine);
    } else {
        _snwprintf(cmd, 5 * MAX_PATH,
                   L"\"%ls\" start --always-new-process -- \"%ls\"",
                   exe, engine);
    }

    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    ZeroMemory(&pi, sizeof(pi));

    if (!CreateProcessW(NULL, cmd, NULL, NULL, FALSE,
                        CREATE_NO_WINDOW, NULL, dir, &si, &pi)) {
        MessageBoxW(NULL,
            L"Could not start WezTerm.\n\n"
            L"Reinstall FreeFlix, then retry.",
            L"FreeFlix", MB_ICONERROR | MB_OK);
        return 1;
    }
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
