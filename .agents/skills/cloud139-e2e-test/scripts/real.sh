# 在本轮隔离目录中用 Bash source，配置和二进制使用绝对路径。
c139() {
    # 只允许准备任务向全新的独立配置登录，防止后续阶段重新扫码或覆盖身份。
    if [[ ${1:-} == login ]]; then
        if [[ ${CASE_ID:-} != 1.2 || -z ${CONFIG:-} || -e $CONFIG || -L $CONFIG ]]; then
            echo '登录仅允许在 1.2 初始化本轮新配置' >&2
            return 2
        fi
    elif [[ ! -s ${CONFIG:-} ]]; then
        echo '本轮配置不可用，停止真实任务' >&2
        return 2
    fi
    local options=(run --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG")
    if [[ ${EXPECT_CLAP_ERROR:-} == 1 ]]; then options+=(--expect-clap-error); fi
    local limits=() limit
    read -r -a limits <<< "${REQUEST_LIMITS:-}"
    for limit in ${limits[@]+"${limits[@]}"}; do
        options+=(--request-limit "$limit")
    done
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" "${options[@]}" \
        --case "${CASE_ID:?请登记用例编号}" --purpose "${PURPOSE:-case}" \
        --expected-exit "${EXPECTED_EXIT:-0}" -- "$@"
}
check_root() {
    [[ -s ${CONFIG:-} ]] || return 2
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" check-root --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG" \
        --case "${CASE_ID:?请登记用例编号}" --name "${CLOUD#/}" --expect "$1"
}
