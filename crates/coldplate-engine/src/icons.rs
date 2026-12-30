use coldplate_ipc::Finish;

mod more;

const ICONS: [(&str, &str); 28] = [
    (
        "check-circle",
        "M 2 12 A 10 10 0 1 1 22 12 A 10 10 0 1 1 2 12 Z M 4 12 A 8 8 0 1 1 20 12 A 8 8 0 1 1 4 12 Z M 8.207 11.293 L 10.5 13.586 L 15.793 8.293 A 1 1 0 1 1 17.207 9.707 L 11.207 15.707 A 1 1 0 0 1 9.793 15.707 L 6.793 12.707 A 1 1 0 0 1 8.207 11.293 Z",
    ),
    (
        "warning",
        "M 11.133 3.001 A 1 1 0 0 1 12.867 3.001 L 22.367 19.501 A 1 1 0 0 1 21.5 21 L 2.5 21 A 1 1 0 0 1 1.633 19.501 Z M 13 11 L 13 13 A 1 1 0 0 1 11 13 L 11 11 A 1 1 0 0 1 13 11 Z M 11 16.5 A 1 1 0 1 1 13 16.5 A 1 1 0 1 1 11 16.5 Z",
    ),
    (
        "fan",
        "M 12 8.5 L 12 3.127 A 1 1 0 0 1 13.25 2.159 A 5 5 0 0 1 15.279 10.775 A 3.5 3.5 0 0 1 15.5 12 L 15.5 12 L 20.873 12 A 1 1 0 0 1 21.841 13.25 A 5 5 0 0 1 13.225 15.279 A 3.5 3.5 0 0 1 12 15.5 L 12 15.5 L 12 20.873 A 1 1 0 0 1 10.75 21.841 A 5 5 0 0 1 8.721 13.225 A 3.5 3.5 0 0 1 8.5 12 L 8.5 12 L 3.127 12 A 1 1 0 0 1 2.159 10.75 A 5 5 0 0 1 10.775 8.721 A 3.5 3.5 0 0 1 12 8.5 Z M 10.5 12 A 1.5 1.5 0 1 1 13.5 12 A 1.5 1.5 0 1 1 10.5 12 Z",
    ),
    (
        "bell",
        "M 6 15 L 6 9 A 6 6 0 0 1 18 9 L 18 15 L 20 15 A 1 1 0 0 1 21 16 L 21 16 A 1 1 0 0 1 20 17 L 4 17 A 1 1 0 0 1 3 16 L 3 16 A 1 1 0 0 1 4 15 L 6 15 Z M 8 15 L 8 9 A 4 4 0 0 1 16 9 L 16 15 L 8 15 Z M 11 18.5 L 13 18.5 A 1 1 0 0 1 13 20.5 L 11 20.5 A 1 1 0 0 1 11 18.5 Z",
    ),
    (
        "gauge",
        "M 3.34 19 A 10 10 0 1 1 20.66 19 A 1 1 0 1 1 18.928 18 A 8 8 0 1 0 5.072 18 A 1 1 0 1 1 3.34 19 Z M 12.518 12.068 L 14.793 9.793 A 1 1 0 1 1 16.207 11.207 L 13.932 13.482 A 2 2 0 1 1 12.518 12.068 Z",
    ),
    (
        "pressure",
        "M 13 17.937 L 13 20 L 16 20 A 1 1 0 0 1 17 21 L 17 21 A 1 1 0 0 1 16 22 L 8 22 A 1 1 0 0 1 7 21 L 7 21 A 1 1 0 0 1 8 20 L 11 20 L 11 17.937 A 8 8 0 1 1 13 17.937 Z M 6 10 A 6 6 0 1 1 18 10 A 6 6 0 1 1 6 10 Z M 12.518 8.068 L 13.793 6.793 A 1 1 0 0 1 15.207 8.207 L 13.932 9.482 A 2 2 0 1 1 12.518 8.068 Z",
    ),
    (
        "thermometer",
        "M 9 5 A 3 3 0 0 1 15 5 L 15 13 A 5 5 0 1 1 9 13 L 9 5 Z M 11 5 A 1 1 0 0 1 13 5 L 13 14.172 A 3 3 0 1 1 11 14.172 L 11 5 Z M 10.5 17 A 1.5 1.5 0 1 1 13.5 17 A 1.5 1.5 0 1 1 10.5 17 Z",
    ),
    (
        "drop",
        "M 12.866 2.5 L 18.062 11.5 A 7 7 0 1 1 5.938 11.5 L 11.134 2.5 A 1 1 0 0 1 12.866 2.5 Z M 12 5 L 16.33 12.5 A 5 5 0 1 1 7.67 12.5 L 12 5 Z",
    ),
    (
        "flow",
        "M 2.2 5.4 A 4.75 4.75 0 0 1 9.8 5.4 A 2.75 2.75 0 0 0 14.2 5.4 A 4.75 4.75 0 0 1 21.8 5.4 A 1 1 0 1 1 20.2 6.6 A 2.75 2.75 0 0 0 15.8 6.6 A 4.75 4.75 0 0 1 8.2 6.6 A 2.75 2.75 0 0 0 3.8 6.6 A 1 1 0 0 1 2.2 5.4 Z M 2.2 11.4 A 4.75 4.75 0 0 1 9.8 11.4 A 2.75 2.75 0 0 0 14.2 11.4 A 4.75 4.75 0 0 1 21.8 11.4 A 1 1 0 1 1 20.2 12.6 A 2.75 2.75 0 0 0 15.8 12.6 A 4.75 4.75 0 0 1 8.2 12.6 A 2.75 2.75 0 0 0 3.8 12.6 A 1 1 0 0 1 2.2 11.4 Z M 2.2 17.4 A 4.75 4.75 0 0 1 9.8 17.4 A 2.75 2.75 0 0 0 14.2 17.4 A 4.75 4.75 0 0 1 21.8 17.4 A 1 1 0 0 1 20.2 18.6 A 2.75 2.75 0 0 0 15.8 18.6 A 4.75 4.75 0 0 1 8.2 18.6 A 2.75 2.75 0 0 0 3.8 18.6 A 1 1 0 0 1 2.2 17.4 Z",
    ),
    (
        "pump",
        "M 11 4 L 20 4 A 1 1 0 0 1 20 6 L 11 6 A 6 6 0 1 0 15.472 8 L 20 8 A 1 1 0 0 1 20 10 L 18.746 10 A 8 8 0 1 1 11 4 Z M 7.5 12 A 3.5 3.5 0 1 1 14.5 12 A 3.5 3.5 0 1 1 7.5 12 Z M 9.5 12 A 1.5 1.5 0 1 1 12.5 12 A 1.5 1.5 0 1 1 9.5 12 Z",
    ),
    (
        "controller",
        "M 7 6 L 8 6 L 8 3 A 1 1 0 0 1 9 2 L 9 2 A 1 1 0 0 1 10 3 L 10 6 L 14 6 L 14 3 A 1 1 0 0 1 15 2 L 15 2 A 1 1 0 0 1 16 3 L 16 6 L 17 6 A 1 1 0 0 1 18 7 L 18 8 L 21 8 A 1 1 0 0 1 22 9 L 22 9 A 1 1 0 0 1 21 10 L 18 10 L 18 14 L 21 14 A 1 1 0 0 1 22 15 L 22 15 A 1 1 0 0 1 21 16 L 18 16 L 18 17 A 1 1 0 0 1 17 18 L 16 18 L 16 21 A 1 1 0 0 1 15 22 L 15 22 A 1 1 0 0 1 14 21 L 14 18 L 10 18 L 10 21 A 1 1 0 0 1 9 22 L 9 22 A 1 1 0 0 1 8 21 L 8 18 L 7 18 A 1 1 0 0 1 6 17 L 6 16 L 3 16 A 1 1 0 0 1 2 15 L 2 15 A 1 1 0 0 1 3 14 L 6 14 L 6 10 L 3 10 A 1 1 0 0 1 2 9 L 2 9 A 1 1 0 0 1 3 8 L 6 8 L 6 7 A 1 1 0 0 1 7 6 Z M 8 8 L 16 8 L 16 16 L 8 16 L 8 8 Z M 11 10 L 13 10 A 1 1 0 0 1 14 11 L 14 13 A 1 1 0 0 1 13 14 L 11 14 A 1 1 0 0 1 10 13 L 10 11 A 1 1 0 0 1 11 10 Z",
    ),
    (
        "switch-on",
        "M 8 6 L 16 6 A 6 6 0 0 1 22 12 L 22 12 A 6 6 0 0 1 16 18 L 8 18 A 6 6 0 0 1 2 12 L 2 12 A 6 6 0 0 1 8 6 Z M 12 12 A 4 4 0 1 1 20 12 A 4 4 0 1 1 12 12 Z",
    ),
    (
        "switch-off",
        "M 8 6 L 16 6 A 6 6 0 0 1 22 12 L 22 12 A 6 6 0 0 1 16 18 L 8 18 A 6 6 0 0 1 2 12 L 2 12 A 6 6 0 0 1 8 6 Z M 8 8 L 16 8 A 4 4 0 0 1 20 12 L 20 12 A 4 4 0 0 1 16 16 L 8 16 A 4 4 0 0 1 4 12 L 4 12 A 4 4 0 0 1 8 8 Z M 5.5 12 A 2.5 2.5 0 1 1 10.5 12 A 2.5 2.5 0 1 1 5.5 12 Z",
    ),
    (
        "bolt",
        "M 14.143 3.569 L 13.5 10 L 18 10 A 1 1 0 0 1 18.8 11.6 L 11.652 21.131 A 1 1 0 0 1 9.857 20.431 L 10.5 14 L 6 14 A 1 1 0 0 1 5.2 12.4 L 12.348 2.869 A 1 1 0 0 1 14.143 3.569 Z",
    ),
    (
        "dot",
        "M 7.5 12 A 4.5 4.5 0 1 1 16.5 12 A 4.5 4.5 0 1 1 7.5 12 Z",
    ),
    (
        "picture",
        "M 4 4 L 20 4 A 1 1 0 0 1 21 5 L 21 19 A 1 1 0 0 1 20 20 L 4 20 A 1 1 0 0 1 3 19 L 3 5 A 1 1 0 0 1 4 4 Z M 5 6 L 19 6 L 19 15 L 15.207 11.207 A 1 1 0 0 0 13.793 11.207 L 10 15 L 9.207 14.207 A 1 1 0 0 0 7.793 14.207 L 5 17 L 5 6 Z M 7 9.5 A 1.5 1.5 0 1 1 10 9.5 A 1.5 1.5 0 1 1 7 9.5 Z",
    ),
    (
        "moon",
        "M 21.808 13.951 A 10 10 0 1 1 10.049 2.192 A 1 1 0 0 1 10.997 3.831 A 6.5 6.5 0 0 0 20.169 13.003 A 1 1 0 0 1 21.808 13.951 Z M 18.891 16.063 A 8 8 0 1 1 7.937 5.109 A 8.5 8.5 0 0 0 18.891 16.063 Z",
    ),
    (
        "sun",
        "M 7 12 A 5 5 0 1 1 17 12 A 5 5 0 1 1 7 12 Z M 9 12 A 3 3 0 1 1 15 12 A 3 3 0 1 1 9 12 Z M 20 11 L 21 11 A 1 1 0 0 1 21 13 L 20 13 A 1 1 0 0 1 20 11 Z M 18.364 16.95 L 19.071 17.657 A 1 1 0 0 1 17.657 19.071 L 16.95 18.364 A 1 1 0 0 1 18.364 16.95 Z M 13 20 L 13 21 A 1 1 0 0 1 11 21 L 11 20 A 1 1 0 0 1 13 20 Z M 7.05 18.364 L 6.343 19.071 A 1 1 0 0 1 4.929 17.657 L 5.636 16.95 A 1 1 0 0 1 7.05 18.364 Z M 4 13 L 3 13 A 1 1 0 0 1 3 11 L 4 11 A 1 1 0 0 1 4 13 Z M 5.636 7.05 L 4.929 6.343 A 1 1 0 0 1 6.343 4.929 L 7.05 5.636 A 1 1 0 0 1 5.636 7.05 Z M 11 4 L 11 3 A 1 1 0 0 1 13 3 L 13 4 A 1 1 0 0 1 11 4 Z M 16.95 5.636 L 17.657 4.929 A 1 1 0 0 1 19.071 6.343 L 18.364 7.05 A 1 1 0 0 1 16.95 5.636 Z",
    ),
    (
        "flame",
        "M 14.489 2.852 A 19.105 19.105 0 0 0 17.734 10.985 A 7 7 0 1 1 5.06 14.088 L 6.009 6.87 A 1 1 0 0 1 7.814 6.419 L 9.646 8.983 A 10.689 10.689 0 0 0 12.507 2.882 A 1 1 0 0 1 14.489 2.852 Z M 13.431 6.904 A 21.105 21.105 0 0 0 16.096 12.132 A 5 5 0 1 1 7.043 14.348 L 7.661 9.646 L 9.294 11.932 A 12.689 12.689 0 0 0 13.431 6.904 Z",
    ),
    (
        "leaf",
        "M 2.293 20.293 L 5.277 17.309 A 14.434 14.434 0 0 1 20.882 2.203 A 1 1 0 0 1 21.797 3.118 A 14.434 14.434 0 0 1 6.691 18.723 L 3.707 21.707 A 1 1 0 0 1 2.293 20.293 Z M 7.33 15.256 A 12.434 12.434 0 0 1 19.845 4.155 A 12.434 12.434 0 0 1 8.744 16.67 L 15.85 9.564 A 1 1 0 0 0 14.436 8.15 Z",
    ),
    (
        "power",
        "M 17.736 3.808 A 10 10 0 1 1 6.264 3.808 A 1 1 0 1 1 7.411 5.447 A 8 8 0 1 0 16.589 5.447 A 1 1 0 1 1 17.736 3.808 Z M 13 3 L 13 11 A 1 1 0 0 1 11 11 L 11 3 A 1 1 0 0 1 13 3 Z",
    ),
    (
        "star",
        "M 12.909 3.083 L 15.319 8.331 L 21.056 9.002 A 1 1 0 0 1 21.618 10.731 L 17.371 14.645 L 18.506 20.308 A 1 1 0 0 1 17.035 21.377 L 12 18.547 L 6.965 21.377 A 1 1 0 0 1 5.494 20.308 L 6.629 14.645 L 2.382 10.731 A 1 1 0 0 1 2.944 9.002 L 8.681 8.331 L 11.091 3.083 A 1 1 0 0 1 12.909 3.083 Z M 12 5.896 L 13.971 10.187 L 18.661 10.736 L 15.189 13.936 L 16.117 18.566 L 12 16.253 L 7.883 18.566 L 8.811 13.936 L 5.339 10.736 L 10.029 10.187 L 12 5.896 Z",
    ),
    (
        "plus",
        "M 12 4 L 12 4 A 1 1 0 0 1 13 5 L 13 11 L 19 11 A 1 1 0 0 1 20 12 L 20 12 A 1 1 0 0 1 19 13 L 13 13 L 13 19 A 1 1 0 0 1 12 20 L 12 20 A 1 1 0 0 1 11 19 L 11 13 L 5 13 A 1 1 0 0 1 4 12 L 4 12 A 1 1 0 0 1 5 11 L 11 11 L 11 5 A 1 1 0 0 1 12 4 Z",
    ),
    (
        "minus",
        "M 5 11 L 19 11 A 1 1 0 0 1 19 13 L 5 13 A 1 1 0 0 1 5 11 Z",
    ),
    (
        "reset",
        "M 12 7 L 6.914 7 L 8.207 8.293 A 1 1 0 0 1 6.793 9.707 L 3.793 6.707 A 1 1 0 0 1 3.793 5.293 L 6.793 2.293 A 1 1 0 0 1 8.207 3.707 L 6.914 5 L 12 5 A 8.5 8.5 0 1 1 3.5 13.5 A 1 1 0 0 1 5.5 13.5 A 6.5 6.5 0 1 0 12 7 Z",
    ),
    (
        "slider",
        "M 12.873 11 L 21 11 A 1 1 0 0 1 21 13 L 12.873 13 A 4 4 0 0 1 5.127 13 L 3 13 A 1 1 0 0 1 3 11 L 5.127 11 A 4 4 0 0 1 12.873 11 Z M 7 12 A 2 2 0 1 1 11 12 A 2 2 0 1 1 7 12 Z",
    ),
    (
        "gamepad",
        "M 7 5 L 17 5 A 5 5 0 0 1 22 10 L 22 16 A 4 4 0 0 1 15.6 19.2 A 6 6 0 0 0 8.4 19.2 A 4 4 0 0 1 2 16 L 2 10 A 5 5 0 0 1 7 5 Z M 7 7 L 17 7 A 3 3 0 0 1 20 10 L 20 16 A 2 2 0 0 1 16.8 17.6 A 8 8 0 0 0 7.2 17.6 A 2 2 0 0 1 4 16 L 4 10 A 3 3 0 0 1 7 7 Z M 8.5 9.5 L 8.5 9.5 A 1 1 0 0 1 9.5 10.5 L 9.5 11 L 10 11 A 1 1 0 0 1 11 12 L 11 12 A 1 1 0 0 1 10 13 L 9.5 13 L 9.5 13.5 A 1 1 0 0 1 8.5 14.5 L 8.5 14.5 A 1 1 0 0 1 7.5 13.5 L 7.5 13 L 7 13 A 1 1 0 0 1 6 12 L 6 12 A 1 1 0 0 1 7 11 L 7.5 11 L 7.5 10.5 A 1 1 0 0 1 8.5 9.5 Z M 13.5 13.5 A 1 1 0 1 1 15.5 13.5 A 1 1 0 1 1 13.5 13.5 Z M 16 11 A 1 1 0 1 1 18 11 A 1 1 0 1 1 16 11 Z",
    ),
    (
        "snowflake",
        "M 11 10.268 L 11 6.327 L 9.335 5.366 A 1 1 0 0 1 10.335 3.634 L 11 4.018 L 11 3 A 1 1 0 0 1 13 3 L 13 4.018 L 13.665 3.634 A 1 1 0 0 1 14.665 5.366 L 13 6.327 L 13 10.268 L 16.413 8.298 L 16.413 6.375 A 1 1 0 1 1 18.413 6.375 L 18.413 7.143 L 19.294 6.634 A 1 1 0 0 1 20.294 8.366 L 19.413 8.875 L 20.078 9.259 A 1 1 0 0 1 19.078 10.991 L 17.413 10.03 L 14 12 L 17.413 13.97 L 19.078 13.009 A 1 1 0 0 1 20.078 14.741 L 19.413 15.125 L 20.294 15.634 A 1 1 0 1 1 19.294 17.366 L 18.413 16.857 L 18.413 17.625 A 1 1 0 1 1 16.413 17.625 L 16.413 15.702 L 13 13.732 L 13 17.673 L 14.665 18.634 A 1 1 0 0 1 13.665 20.366 L 13 19.982 L 13 21 A 1 1 0 0 1 11 21 L 11 19.982 L 10.335 20.366 A 1 1 0 0 1 9.335 18.634 L 11 17.673 L 11 13.732 L 7.587 15.702 L 7.587 17.625 A 1 1 0 1 1 5.587 17.625 L 5.587 16.857 L 4.706 17.366 A 1 1 0 1 1 3.706 15.634 L 4.587 15.125 L 3.922 14.741 A 1 1 0 0 1 4.922 13.009 L 6.587 13.97 L 10 12 L 6.587 10.03 L 4.922 10.991 A 1 1 0 0 1 3.922 9.259 L 4.587 8.875 L 3.706 8.366 A 1 1 0 0 1 4.706 6.634 L 5.587 7.143 L 5.587 6.375 A 1 1 0 0 1 7.587 6.375 L 7.587 8.298 Z",
    ),
];

/// As the window offers them, in groups.
pub const GROUPS: [&[&str]; 5] = [
    &[
        "slider",
        "fan",
        "wind-power",
        "pump",
        "cyclone",
        "gauge",
        "opacity",
        "lightbulb",
        "show-chart",
        "bar-chart",
        "ssid-chart",
        "pressure",
        "notifications-active",
        "account-tree",
        "keyboard",
        "apps",
        "switch-on",
        "settings",
        "dashboard",
        "monitor",
        "route",
        "electrical-services",
        "sync",
        "info",
        "cable",
        "layers",
        "warning",
        "monitor-heart",
        "propane-tank",
        "power",
        "radio-button-checked",
        "adjust",
        "album",
        "av-timer",
        "pin",
        "timelapse",
        "speed",
        "thermometer",
        "drop",
        "flow",
        "flame",
        "snowflake",
        "sun",
        "air",
        "thermostat",
        "controller",
        "bell",
        "switch-off",
    ],
    &[
        "folder",
        "home",
        "arrow-circle-up",
        "arrow-circle-down",
        "arrow-circle-left",
        "arrow-circle-right",
        "article",
        "person",
        "star",
        "anchor",
        "bolt",
        "dot",
        "panorama-fish-eye",
        "change-history",
        "crop-square",
        "chat",
        "touch-app",
        "help",
        "delete",
        "link",
        "picture",
        "check-circle",
        "moon",
        "leaf",
    ],
    &[
        "swap-vert",
        "exposure",
        "compress",
        "vertical-align-top",
        "vertical-align-bottom",
        "expand",
        "check-box",
        "indeterminate-check-box",
        "add-box",
        "edit",
        "plus",
        "minus",
        "reset",
    ],
    &["gamepad", "videogame-asset", "casino", "extension"],
    &[
        "letter-a",
        "number-0",
        "number-1",
        "number-2",
        "number-3",
        "number-4",
        "number-5",
        "number-6",
        "number-7",
        "number-8",
        "number-9",
        "number-10",
    ],
];

fn all() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    ICONS.iter().chain(&more::MORE)
}

pub fn commands(name: &str) -> &'static str {
    all()
        .find(|(known, _)| *known == name)
        .or_else(|| ICONS.iter().find(|(known, _)| *known == "dot"))
        .map_or("", |(_, commands)| commands)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    GROUPS.into_iter().flatten().copied()
}

macro_rules! art {
    ($finish:literal, $file:literal) => {
        concat!(
            "../../../assets/icons/flow-window/",
            $finish,
            "/hicolor/",
            $file
        )
    };
}

fn png(finish: Finish) -> &'static [u8] {
    match finish {
        Finish::Copper => include_bytes!(art!(
            "copper",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
        Finish::Black => include_bytes!(art!(
            "black",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
        Finish::White => include_bytes!(art!(
            "white",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
    }
}

pub fn pixels(finish: Finish) -> Option<(u32, u32, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png(finish)));
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    pixels.truncate(info.buffer_size());
    Some((info.width, info.height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_stands_in_one_group_and_can_be_drawn() {
        let mut offered: Vec<&str> = names().collect();
        let mut drawn: Vec<&str> = all().map(|(name, _)| *name).collect();
        offered.sort_unstable();
        drawn.sort_unstable();
        assert_eq!(offered, drawn);
        drawn.dedup();
        assert_eq!(offered.len(), drawn.len());
        for name in names() {
            assert!(!crate::tray::icon_picture(name, 0).is_empty(), "{name}");
        }
    }
}
