/// Every builtin (for Tab completion; `run` is a prefix, not a command).
pub const NAMES: &[&str] = &[
    "coredump","autologin","useradd","userdel","usermod","groupadd","groupdel","sudoers","setfacl","getfacl","setfattr","getfattr","ulimit","top","ytop","pstree","pgrep","killall","crashes",
    "id","whoami","groups","chown","chgrp","umask", "cat", "cd", "clear", "cp", "date", "df", "echo", "exit", "export", "help", "history", "jobs", "fg", "bg",
    "kill", "ls", "mem", "mic-test", "svc", "mkdir", "mv", "poweroff", "shutdown", "ps", "pwd", "reboot", "rm",
    "rmdir", "run", "shift", "stat", "sync", "threads", "touch", "uname", "unset", "uptime",
    "write", ":", ".", "[", "break", "continue", "false", "local", "printf", "read", "return",
    "set", "source", "test", "true", "wait", "basename", "command", "dirname", "mktemp", "seq",
    "sleep", "tee", "type", "which",
];

