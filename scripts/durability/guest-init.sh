#!/bin/busybox sh
export PATH=/bin
/bin/busybox --install -s /bin
mkdir -p /proc /sys /dev /tmp /data
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mount -t tmpfs -o size=1g,mode=1777 tmpfs /tmp

mode= case_id= nonce= filesystem= uuid= test_name=
for word in $(cat /proc/cmdline); do
    case $word in
        talos_mode=*) mode=${word#*=} ;;
        talos_case=*) case_id=${word#*=} ;;
        talos_nonce=*) nonce=${word#*=} ;;
        talos_fs=*) filesystem=${word#*=} ;;
        talos_uuid=*) uuid=${word#*=} ;;
        talos_test=*) test_name=${word#*=} ;;
    esac
done

stty -F /dev/ttyS1 115200 raw -echo
exec 3>/dev/ttyS1

emit() {
    printf 'TALOS {"event":"%s","nonce":"%s","case_id":"%s"%s}\n' \
        "$1" "$nonce" "$case_id" "$2" >&3
}

stop() {
    exec 3>&-
    poweroff -f
    sleep 60
}

refuse() {
    emit refused ",\"reason\":\"$1\""
    stop
}

emit boot ",\"mode\":\"$mode\",\"boot_id\":\"$(cat /proc/sys/kernel/random/boot_id)\",\"kernel\":\"$(uname -r)\""

case $mode in
    prepare | restore | exercise | verify | damage | poweroff) ;;
    *) refuse "unknown mode" ;;
esac
case $filesystem in
    ext4 | xfs) ;;
    *) refuse "unsupported filesystem" ;;
esac

while read -r module; do
    insmod "/modules/$module" || echo "module $module was not loaded"
done <"/modules/$filesystem"

waited=0
while [ ! -b /dev/vda ]; do
    [ "$waited" -lt 60 ] || refuse "the data disk did not appear"
    waited=$((waited + 1))
    sleep 0.5
done
found=$(blkid /dev/vda)
case $found in
    *"UUID=\"$uuid\""*) ;;
    *) refuse "the data disk has another filesystem UUID" ;;
esac
case $found in
    *"TYPE=\"$filesystem\""*) ;;
    *) refuse "the data disk has another filesystem type" ;;
esac
mount -t "$filesystem" /dev/vda /data || refuse "the data disk could not be mounted"
mounted=$(grep ' /data ' /proc/mounts)
set -- $mounted
[ "$1" = /dev/vda ] && [ "$3" = "$filesystem" ] || refuse "the data directory is not the test disk"
available=$(df -k /data | tail -n 1 | awk '{print $4}')
[ "$available" -gt 524288 ] || refuse "the data disk has too little free space"
emit mounted ",\"source\":\"$1\",\"filesystem\":\"$3\",\"options\":\"$4\",\"uuid\":\"$uuid\",\"available_kib\":$available"

[ "$mode" != poweroff ] || stop

env -i PATH=/bin HOME=/tmp TMPDIR=/tmp TZ=UTC RUST_BACKTRACE=1 \
    TALOS_GUEST_MODE="$mode" TALOS_GUEST_CASE="$case_id" TALOS_GUEST_NONCE="$nonce" \
    TALOS_GUEST_DATA=/data TALOS_GUEST_FIXTURES=/fixtures TALOS_GUEST_EVENTS=/dev/ttyS1 \
    /talos-tests "$test_name" --ignored --exact --nocapture --test-threads=1 >/dev/console 2>&1
emit finished ",\"status\":$?"
umount /data && emit unmounted ""
stop
