#!/usr/bin/env bash
# Which key-exchange group is negotiated (CRM-T360, guidance rule 9). The TLS libraries used here do
# not report it, so this asks from outside. Needs OpenSSL 3.5 or later (`OPENSSL=` names one).
#
#   scripts/check-tls-group.sh peer host:port        # does this peer agree X25519MLKEM768?
#   scripts/check-tls-group.sh client <command>...   # which group does this client agree? `{url}` in
#                                                    # the command is replaced by a local server's
#
# `peer` shows what the peer offers to OpenSSL, not what the service negotiated with it. `client`
# runs a local server and reads its trace; the certificate is self-signed, so the client may refuse
# it afterwards, and the group is already chosen by then. A container reaches the server at
# CHECK_HOST (host.containers.internal by default). Exit 0 for the hybrid, 1 otherwise.
set -euo pipefail

openssl_bin="${OPENSSL:-openssl}"
hybrid="X25519MLKEM768"
host="${CHECK_HOST:-host.containers.internal}"

if ! grep -q "${hybrid}" <<<"$("${openssl_bin}" list -tls-groups 2>/dev/null)"; then
  echo "check-tls-group: ${openssl_bin} does not know ${hybrid}; set OPENSSL to 3.5 or later" >&2
  exit 2
fi

verdict() {
  if [[ -z "$1" ]]; then
    echo "check-tls-group: no key exchange was seen" >&2
    exit 2
  fi
  echo "negotiated group: $1"
  [[ "$1" == "${hybrid}" ]]
}

case "${1:-}" in
  peer)
    [[ $# -eq 2 ]] || { echo "usage: $0 peer host:port" >&2; exit 2; }
    out="$("${openssl_bin}" s_client -connect "$2" -servername "${2%:*}" -tls1_3 -trace </dev/null 2>&1 || true)"
    ;;
  client)
    shift
    [[ $# -ge 1 ]] || { echo "usage: $0 client <command>..." >&2; exit 2; }
    work="$(mktemp -d)"
    port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("", 0)); print(s.getsockname()[1])')"
    "${openssl_bin}" req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 \
      -subj "/CN=${host}" -keyout "${work}/key.pem" -out "${work}/cert.pem" 2>/dev/null
    # -rev keeps the server reading until the client leaves; its trace is what is wanted.
    sleep 600 | "${openssl_bin}" s_server -accept "${port}" -cert "${work}/cert.pem" -key "${work}/key.pem" \
      -tls1_3 -trace >"${work}/trace" 2>&1 &
    trap 'kill %1 2>/dev/null || true; pkill -f "s_server -accept ${port} " 2>/dev/null || true; rm -rf "${work}"' EXIT
    sleep 1
    command=()
    for word in "$@"; do command+=("${word//\{url\}/https://${host}:${port}}"); done
    "${command[@]}" >"${work}/client" 2>&1 &
    client=$!
    for _ in $(seq 1 "${CHECK_WAIT_SECONDS:-60}"); do
      grep -q "ServerHello, Length" "${work}/trace" && break
      kill -0 "${client}" 2>/dev/null || { sleep 1; break; }
      sleep 1
    done
    kill "${client}" 2>/dev/null || true
    out="$(cat "${work}/trace")"
    grep -q "ServerHello, Length" <<<"${out}" || sed -n '1,20p' "${work}/client" >&2
    ;;
  *)
    echo "usage: $0 peer host:port | client <command>..." >&2
    exit 2
    ;;
esac

# The group of the first ServerHello's key share. A HelloRetryRequest is also a ServerHello and
# names the group asked for, which is then the one used.
verdict "$(awk '/ServerHello, Length/ { server = 1 } server && /NamedGroup:/ { print $2; exit }' <<<"${out}")"
