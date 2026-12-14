#include <CoreFoundation/CoreFoundation.h>
#include <SystemConfiguration/SystemConfiguration.h>
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <net/if.h>
#include <net/if_dl.h>
#include <net/if_mib.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/proc_info.h>
#include <sys/socket.h>
#include <sys/sysctl.h>
#include <termios.h>
#include <unistd.h>
#include <util.h>

typedef struct {
    uint16_t local_port;
    uint16_t remote_port;
    uint8_t proto;   /* 6 = TCP, 17 = UDP */
    uint8_t is_ipv6; /* 0 = IPv4, 1 = IPv6 */
} nn_port_entry;

int32_t nn_list_pids(int32_t *out_pids, int32_t max_pids) {
    if (!out_pids || max_pids <= 0) {
        return 0;
    }
    int needed = proc_listallpids(NULL, 0);
    if (needed <= 0) {
        return 0;
    }
    int cap = needed + 64;
    int *buf = (int *)malloc((size_t)cap * sizeof(int));
    if (!buf) {
        return 0;
    }
    int bytes = proc_listallpids(buf, cap * (int)sizeof(int));
    if (bytes <= 0) {
        free(buf);
        return 0;
    }
    int count = bytes / (int)sizeof(int);
    int written = 0;
    for (int i = 0; i < count && written < max_pids; i++) {
        if (buf[i] > 0) {
            out_pids[written++] = (int32_t)buf[i];
        }
    }
    free(buf);
    return written;
}

int32_t nn_pid_path(int32_t pid, char *buf, uint32_t buf_len) {
    if (!buf || buf_len == 0 || pid <= 0) {
        return 0;
    }
    int ret = proc_pidpath((int)pid, buf, buf_len);
    if (ret <= 0) {
        buf[0] = '\0';
        return 0;
    }
    return (int32_t)ret;
}

int32_t nn_pid_inet_ports(int32_t pid, nn_port_entry *out_entries, int32_t max_entries) {
    if (pid <= 0 || !out_entries || max_entries <= 0) {
        return 0;
    }

    int buf_size = proc_pidinfo((int)pid, PROC_PIDLISTFDS, 0, NULL, 0);
    if (buf_size <= 0) {
        return 0;
    }
    buf_size += (int)(16 * sizeof(struct proc_fdinfo));
    struct proc_fdinfo *fds = (struct proc_fdinfo *)malloc((size_t)buf_size);
    if (!fds) {
        return 0;
    }

    int actual_bytes = proc_pidinfo((int)pid, PROC_PIDLISTFDS, 0, fds, buf_size);
    if (actual_bytes <= 0) {
        free(fds);
        return 0;
    }

    int num_fds = actual_bytes / (int)sizeof(struct proc_fdinfo);
    int written = 0;

    for (int i = 0; i < num_fds && written < max_entries; i++) {
        if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) {
            continue;
        }
        struct socket_fdinfo si;
        int ret = proc_pidfdinfo((int)pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO, &si, (int)sizeof(si));
        if (ret < (int)sizeof(si)) {
            continue;
        }

        int family = si.psi.soi_family;
        if (family != AF_INET && family != AF_INET6) {
            continue;
        }
        uint8_t is_ipv6 = (family == AF_INET6) ? 1 : 0;

        if (si.psi.soi_kind == SOCKINFO_TCP) {
            int state = si.psi.soi_proto.pri_tcp.tcpsi_state;
            if (state == TSI_S_LISTEN || state == TSI_S_CLOSED) {
                continue;
            }
            uint16_t lport = ntohs((uint16_t)si.psi.soi_proto.pri_tcp.tcpsi_ini.insi_lport);
            uint16_t fport = ntohs((uint16_t)si.psi.soi_proto.pri_tcp.tcpsi_ini.insi_fport);
            if (lport == 0) {
                continue;
            }
            out_entries[written].local_port = lport;
            out_entries[written].remote_port = fport;
            out_entries[written].proto = 6;
            out_entries[written].is_ipv6 = is_ipv6;
            written++;
        } else if (si.psi.soi_kind == SOCKINFO_IN && si.psi.soi_protocol == IPPROTO_UDP) {
            uint16_t lport = ntohs((uint16_t)si.psi.soi_proto.pri_in.insi_lport);
            uint16_t fport = ntohs((uint16_t)si.psi.soi_proto.pri_in.insi_fport);
            if (lport == 0) {
                continue;
            }
            out_entries[written].local_port = lport;
            out_entries[written].remote_port = fport;
            out_entries[written].proto = 17;
            out_entries[written].is_ipv6 = is_ipv6;
            written++;
        }
    }

    free(fds);
    return written;
}

static int is_excluded_if(const char *name) {
    static const char *prefixes[] = {
        "lo", "awdl", "llw", "anpi", "anri", "bridge", "gif", "stf", "utun", "ap", "nan", "XHC"
    };
    size_t n = sizeof(prefixes) / sizeof(prefixes[0]);
    for (size_t i = 0; i < n; i++) {
        size_t len = strlen(prefixes[i]);
        if (strncmp(name, prefixes[i], len) == 0) {
            return 1;
        }
    }
    return 0;
}

static int query_sc_primary_interface(char *out_buf, uint32_t buf_len) {
    if (!out_buf || buf_len == 0) {
        return 0;
    }
    SCDynamicStoreRef store = SCDynamicStoreCreate(NULL, CFSTR("nnshaperd"), NULL, NULL);
    if (!store) {
        return 0;
    }

    CFStringRef keys[2] = {
        CFSTR("State:/Network/Global/IPv4"),
        CFSTR("State:/Network/Global/IPv6"),
    };
    int found = 0;

    for (size_t i = 0; i < 2 && !found; i++) {
        CFPropertyListRef val = SCDynamicStoreCopyValue(store, keys[i]);
        if (!val) {
            continue;
        }
        if (CFGetTypeID(val) == CFDictionaryGetTypeID()) {
            CFDictionaryRef dict = (CFDictionaryRef)val;
            CFTypeRef iface = CFDictionaryGetValue(dict, CFSTR("PrimaryInterface"));
            if (iface && CFGetTypeID(iface) == CFStringGetTypeID()) {
                if (CFStringGetCString((CFStringRef)iface, out_buf, (CFIndex)buf_len, kCFStringEncodingUTF8) &&
                    out_buf[0] != '\0') {
                    found = 1;
                }
            }
        }
        CFRelease(val);
    }

    CFRelease(store);
    return found;
}

int32_t nn_global_if_bytes(uint64_t *out_rx, uint64_t *out_tx, char *out_primary_if, uint32_t if_buf_len) {
    struct if_nameindex *list = if_nameindex();
    if (!list) {
        return -1;
    }

    uint64_t total_rx = 0;
    uint64_t total_tx = 0;
    uint64_t best_en_bytes = 0;
    char best_if[64] = {0};

    for (size_t i = 0; list[i].if_index != 0 && list[i].if_name != NULL; i++) {
        const char *ifname = list[i].if_name;
        if (is_excluded_if(ifname)) {
            continue;
        }

        struct ifmibdata ifmd;
        size_t len = sizeof(ifmd);
        int mib[6] = { CTL_NET, PF_LINK, NETLINK_GENERIC, IFMIB_IFDATA, (int)list[i].if_index, IFDATA_GENERAL };
        if (sysctl(mib, 6, &ifmd, &len, NULL, 0) != 0) {
            continue;
        }

        unsigned int flags = ifmd.ifmd_flags;
        if ((flags & IFF_LOOPBACK) != 0) {
            continue;
        }
        if ((flags & (IFF_UP | IFF_RUNNING)) != (IFF_UP | IFF_RUNNING)) {
            continue;
        }

        uint64_t rx = (uint64_t)ifmd.ifmd_data.ifi_ibytes;
        uint64_t tx = (uint64_t)ifmd.ifmd_data.ifi_obytes;
        total_rx += rx;
        total_tx += tx;

        uint64_t sum = rx + tx;
        if (strncmp(ifname, "en", 2) == 0) {
            if (best_if[0] == '\0' || sum > best_en_bytes) {
                best_en_bytes = sum;
                snprintf(best_if, sizeof(best_if), "%s", ifname);
            }
        } else if (best_if[0] == '\0') {
            snprintf(best_if, sizeof(best_if), "%s", ifname);
        }
    }

    if_freenameindex(list);

    if (out_rx) {
        *out_rx = total_rx;
    }
    if (out_tx) {
        *out_tx = total_tx;
    }
    if (out_primary_if && if_buf_len > 0) {
        if (!query_sc_primary_interface(out_primary_if, if_buf_len)) {
            if (best_if[0] != '\0') {
                snprintf(out_primary_if, if_buf_len, "%s", best_if);
            } else {
                snprintf(out_primary_if, if_buf_len, "%s", "--");
            }
        }
    }
    return 0;
}

int32_t nn_is_root(void) {
    return (geteuid() == 0) ? 1 : 0;
}

int32_t nn_chown_staff(const char *path) {
    if (!path) {
        return -1;
    }
    /* group 20 is 'staff' on macOS */
    return (int32_t)chown(path, 0, 20);
}

int32_t nn_open_pty(int32_t *out_master, int32_t *out_slave) {
    if (!out_master || !out_slave) {
        return -1;
    }
    int master = -1;
    int slave = -1;
    if (openpty(&master, &slave, NULL, NULL, NULL) != 0) {
        return -1;
    }

    struct termios tio;
    if (tcgetattr(slave, &tio) == 0) {
        tio.c_lflag &= ~(tcflag_t)ECHO;
        tio.c_oflag &= ~(tcflag_t)ONLCR;
        (void)tcsetattr(slave, TCSANOW, &tio);
    }

    int flags = fcntl(master, F_GETFD);
    if (flags >= 0) {
        (void)fcntl(master, F_SETFD, flags | FD_CLOEXEC);
    }

    *out_master = (int32_t)master;
    *out_slave = (int32_t)slave;
    return 0;
}

int32_t nn_poll_read(int32_t fd, int32_t timeout_ms) {
    struct pollfd pfd;
    pfd.fd = fd;
    pfd.events = POLLIN;
    pfd.revents = 0;

    int ret = poll(&pfd, 1, timeout_ms);
    if (ret > 0) {
        return 1;
    }
    if (ret == 0 || (ret < 0 && errno == EINTR)) {
        return 0;
    }
    return -1;
}
