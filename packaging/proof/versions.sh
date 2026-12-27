#!/bin/sh
# Inside a fresh container: the order of the versions, by the package manager itself.
#   versions.sh rpm|deb NEW_VERSION      (NEW_VERSION without release, for example 0.1.171)
# rpm: rpm.vercmp in Fedora; deb: dpkg --compare-versions in Debian or Ubuntu. Exit 1 if one is wrong.
set -u
kind=$1; new=$2
fail=0
cmp_rpm() { rpm --eval "%{lua: print(rpm.vercmp('$1', '$2'))}"; }
check() { # a b: a must sort below b
    case $kind in
        rpm) r=$(cmp_rpm "$1" "$2"); [ "$r" = -1 ] ;;
        deb) dpkg --compare-versions "$1" lt "$2" ;;
    esac
    if [ $? = 0 ]; then echo "PASS: $1 < $2"; else echo "FAIL: $1 is not below $2"; fail=1; fi
}
check 0.1.0-2 0.1.171-1
check 0.1.171-1 0.1.200-1
check 0.1.9-1 0.1.10-1
check 0.1.200-1 0.1.217-1
check 0.1.217-1 "0.2.0~rc1-1"
check "0.2.0~rc1-1" "0.2.0~rc2-1"
check "0.2.0~rc2-1" "0.2.0~rc10-1"
check "0.2.0~rc10-1" 0.2.0-1
check 0.2.0-1 0.2.1-1
check 0.2.1-1 0.2.10-1
check 0.2.10-1 0.3.0-1
# repair releases and the builds between releases (0.M.P.N)
check 0.2.0-1 0.2.0.1-1
check 0.2.0.1-1 0.2.0.10-1
check 0.2.0.10-1 "0.2.1~rc1-1"
check "0.2.1~rc1-1" "0.2.1~rc2-1"
check "0.2.1~rc2-1" 0.2.1-1
check 0.2.1-1 0.2.1.1-1
check 0.2.1.1-1 0.2.2-1
check 0.2.2-1 "0.3.0~rc1-1"
check "0.3.0~rc1-1" 0.3.0-1
check 0.3.0-1 0.3.0.1-1
# the version under test is never below the last published 0.1.N (0.1.217)
case $new in 0.1.217) ;; *) check 0.1.217-1 "$new-1" ;; esac
[ "$kind" = rpm ] && { check 0.1.0-2 0.1.0^20261224.150.gfa78d967-1; check 0.1.0^20261224.150.gfa78d967-1 0.1.171-1; }
[ $fail = 0 ] && echo "RESULT: PASS (versions, $kind)" || echo "RESULT: FAIL (versions, $kind)"
exit $fail
