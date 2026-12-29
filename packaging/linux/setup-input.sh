#!/usr/bin/env bash
set -euo pipefail

RULE_DST="/etc/udev/rules.d/70-dictor.rules"
MOD_DST="/etc/modules-load.d/dictor-uinput.conf"
MANIFEST="/var/lib/dictor/input.sha256"
# The portable GUI supplies its compiled-in rule; never elevate a neighbouring script.
if [[ -n "${BASH_SOURCE[0]:-}" ]]; then
    SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
    RULE_SRC="${SCRIPT_DIR}/70-dictor.rules"
    read_rule() {
        [[ -f "$RULE_SRC" && ! -L "$RULE_SRC" ]] || return 1
        cat "$RULE_SRC"
    }
fi

action="${1:-install}"
if [[ "$#" -gt 1 || ! "$action" =~ ^(install|remove|status)$ ]]; then
    echo "Использование: $0 [install|remove|status]" >&2
    exit 2
fi

managed() {
    [[ -f "$MANIFEST" && ! -L "$MANIFEST" && ! -L "$RULE_DST" && ! -L "$MOD_DST" ]] &&
        sha256sum --status -c "$MANIFEST"
}

if [[ "$action" == status ]]; then
    if managed && [[ -r /dev/uinput && -w /dev/uinput ]]; then
        echo active
        exit 0
    fi
    echo inactive
    exit 1
fi
if [[ "$EUID" -ne 0 ]]; then
    echo "Требуются права администратора (запустите через pkexec или sudo)." >&2
    exit 1
fi

if managed; then
    if [[ "$action" == remove ]]; then
        rm -- "$RULE_DST" "$MOD_DST" "$MANIFEST"
        rmdir /var/lib/dictor 2>/dev/null || :
    fi
else
    for file in "$RULE_DST" "$MOD_DST" "$MANIFEST"; do
        if [[ -e "$file" || -L "$file" ]]; then
            echo "Файл изменён или не принадлежит Диктору: $file. Автоматическое изменение отменено." >&2
            exit 1
        fi
    done
    if [[ "$action" == remove ]]; then exit 0; fi
    rule="$(read_rule)" && [[ -n "$rule" ]] || { echo 'Нет правила 70-dictor.rules' >&2; exit 1; }
    mkdir -p /etc/udev/rules.d /etc/modules-load.d /var/lib/dictor
    umask 022
    set -C
    printf '%s\n' "$rule" > "$RULE_DST"
    printf '# Dictor uaccess\nuinput\n' > "$MOD_DST"
    sha256sum "$RULE_DST" "$MOD_DST" > "$MANIFEST"
fi
if [[ "$action" == install ]]; then
    echo 'Всем процессам активного пользователя предоставляется чтение клавиш и имитация ввода.'
    if command -v modprobe >/dev/null 2>&1; then modprobe uinput || true; fi
fi
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules
    udevadm trigger --subsystem-match=input --action=change
    udevadm trigger --subsystem-match=misc --sysname-match=uinput --action=change
    udevadm settle --timeout=5
fi
echo 'Правила изменены. Для полного применения или отзыва прав может потребоваться повторный вход.'
