# sudo-askpass

Wave 1. Depends on: none. Non-TTY sudo: check sudo -n true first, else sudo -A with a hidden dots askpass mode (macOS system dialog, Linux zenity/kdialog/ssh-askpass), else skip sudo steps and report the terminal hand-off command. No password ever passes through dots' own I/O.
