#!/bin/zsh
# Makes a free, self-signed code-signing certificate called
# "Copycat Self-Signed" in your login Keychain, so every Copycat you build
# counts as the same app: macOS then keeps Accessibility and Screen Recording
# across rebuilds. The private key goes straight into the Keychain; the
# temporary files are deleted. Run once per Mac.
set -euo pipefail

NAME="Copycat Self-Signed"
if security find-identity -p codesigning 2>/dev/null | grep -q "\"$NAME\""; then
  echo "\"$NAME\" is already in your Keychain."
  exit 0
fi

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
chmod 700 "$WORK"
cd "$WORK"

cat > cert.cnf <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
O = Copycat
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
subjectKeyIdentifier = hash
CNF

/usr/bin/openssl req -new -x509 -newkey rsa:3072 -nodes -keyout key.pem -out cert.pem \
  -days 3650 -config cert.cnf 2>/dev/null
PASS=$(/usr/bin/openssl rand -hex 24)
/usr/bin/openssl pkcs12 -export -inkey key.pem -in cert.pem -name "$NAME" -out id.p12 \
  -passout "pass:$PASS" 2>/dev/null
security import id.p12 -k "$HOME/Library/Keychains/login.keychain-db" -P "$PASS" -T /usr/bin/codesign >/dev/null

echo "Created \"$NAME\" in your login Keychain (valid 10 years)."
echo "Back it up from Keychain Access if you build Copycat on another Mac."
