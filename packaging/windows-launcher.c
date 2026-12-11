/*
 * FreeFlix.exe — native Windows launcher (no console window).
 *
 * The app IS WezTerm: this tiny GUI-subsystem binary only starts the WezTerm
 * shipped next to it with FreeFlix's config (which runs freeflix.exe inside the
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

int wmain(void)
{
    wchar_t dir[MAX_PATH];
    dir_of_self(dir, MAX_PATH);
    if (!dir[0]) {
        return 1;
    }

    wchar_t exe[MAX_PATH], cfg[MAX_PATH], cmd[3 * MAX_PATH];
    _snwprintf(exe, MAX_PATH, L"%ls\\wezterm\\wezterm.exe", dir);
    if (GetFileAttributesW(exe) == INVALID_FILE_ATTRIBUTES) {
        /* some builds only ship the GUI binary */
        _snwprintf(exe, MAX_PATH, L"%ls\\wezterm\\wezterm-gui.exe", dir);
    }
    _snwprintf(cfg, MAX_PATH, L"%ls\\wezterm-freeflix.lua", dir);

    if (GetFileAttributesW(exe) == INVALID_FILE_ATTRIBUTES) {
        MessageBoxW(NULL,
            L"WezTerm is missing from this folder.\n\n"
            L"Extract the WHOLE FreeFlix zip (not just the .exe), then run "
            L"FreeFlix.exe again.",
            L"FreeFlix", MB_ICONERROR | MB_OK);
        return 1;
    }
    if (GetFileAttributesW(cfg) == INVALID_FILE_ATTRIBUTES) {
        cfg[0] = L'\0';
    }

    /* --config-file is a GLOBAL option: it MUST come before `start`
     * (`wezterm start --config-file x` fails with "unexpected argument"). */
    if (cfg[0]) {
        _snwprintf(cmd, 3 * MAX_PATH,
                   L"\"%ls\" --config-file \"%ls\" start --always-new-process",
                   exe, cfg);
    } else {
        _snwprintf(cmd, 3 * MAX_PATH, L"\"%ls\" start --always-new-process", exe);
    }

    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    ZeroMemory(&pi, sizeof(pi));

    /* CREATE_NO_WINDOW: wezterm.exe is a console binary, but it only starts the
     * GUI, so hiding its console means the user sees WezTerm's window directly. */
    if (!CreateProcessW(NULL, cmd, NULL, NULL, FALSE,
                        CREATE_NO_WINDOW, NULL, dir, &si, &pi)) {
        MessageBoxW(NULL,
            L"Could not start WezTerm.\n\n"
            L"Make sure the whole FreeFlix folder was extracted, then retry.",
            L"FreeFlix", MB_ICONERROR | MB_OK);
        return 1;
    }
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
