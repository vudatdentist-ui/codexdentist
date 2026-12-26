// The volume itself must be mounted at `root`, on a filesystem that is kept.
export function hasDurableMount(root, mountInfo) {
  return mountInfo.split("\n").some(line => {
    const [left, right] = line.split(" - ");
    if (!left || !right) return false;
    const mount = left.split(" ")[4]?.replace(/\\([0-7]{3})/g, (_match, octal) => String.fromCharCode(parseInt(octal, 8)));
    const filesystem = right.split(" ")[0];
    return mount === root && Boolean(filesystem) && !["overlay", "tmpfs", "ramfs", "squashfs", "proc", "sysfs", "devtmpfs"].includes(filesystem);
  });
}
