# 在本轮隔离目录中用 Bash source，配置和二进制使用绝对路径。
c139() {
    local options=()
    local limits=() limit
    read -r -a limits <<< "${REQUEST_LIMITS:-}"
    for limit in "${limits[@]}"; do
        options+=(--request-limit "$limit")
    done
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" run --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG" \
        --case "${CASE_ID:?请登记用例编号}" --purpose "${PURPOSE:-case}" \
        --expected-exit "${EXPECTED_EXIT:-0}" "${options[@]}" -- "$@"
}
check_root() {
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" check-root --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG" \
        --case "${CASE_ID:?请登记用例编号}" --name "${CLOUD#/}" --expect "$1"
}
