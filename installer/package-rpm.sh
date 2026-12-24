set -euo pipefail
version=$(sed -n 's/^version = "\([0-9.]*\)"/\1/p' Cargo.toml | head -1)
test -n "$version"
if [[ ${GITHUB_REF_TYPE:-} == tag ]]; then
    test "$GITHUB_REF_NAME" = "v$version"
fi
spec=installer/jellyfin-client.spec
system=$(rpm --eval '%{?fedora:fedora}%{?rhel:el}')
arch=$(uname -m)
top=$PWD/target/rpm
mkdir -p "$top/SOURCES" target/dist
tar czf "$top/SOURCES/jellyfin-client-$version.tar.gz" --exclude=./target --exclude=./.git \
    --transform "s,^\.,jellyfin-client-$version," .
spectool --get-files --directory "$top/SOURCES" --define "app_version $version" "$spec"
rpmbuild -bb --define "_topdir $top" --define "app_version $version" "$spec"
built=$(rpm --eval "$top/RPMS/$arch/jellyfin-client-$version-1%{?dist}.$arch.rpm")
install -m644 "$built" "target/dist/Jellyfin-Client-$version-$system-$arch.rpm"
