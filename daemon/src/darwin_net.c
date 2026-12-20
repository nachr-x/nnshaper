#include <CoreFoundation/CoreFoundation.h>
#include <SystemConfiguration/SystemConfiguration.h>
#include <arpa/inet.h>
#include <dispatch/dispatch.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <net/if.h>
#include <net/if_dl.h>
#include <net/if_mib.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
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

/* =========================================================================
 * Event-driven socket lifecycle & byte counter stream via NetworkStatistics
 * (dynamically loaded from dyld shared cache; gracefully falls back on error)
 * ========================================================================= */

typedef struct __NStatManager *NStatManagerRef;
typedef struct __NStatSource *NStatSourceRef;

typedef NStatManagerRef (*fn_NStatManagerCreate)(
    CFAllocatorRef allocator,
    dispatch_queue_t queue,
    void (^source_added)(NStatSourceRef src)
);
typedef void (*fn_NStatManagerDestroy)(NStatManagerRef manager);
typedef int (*fn_NStatManagerAddAllTCP)(NStatManagerRef manager);
typedef int (*fn_NStatManagerAddAllUDP)(NStatManagerRef manager);
typedef void (*fn_NStatManagerQueryAllSources)(NStatManagerRef manager, void (^completion)(void));
typedef void (*fn_NStatManagerQueryAllSourcesDescriptions)(NStatManagerRef manager, void (^completion)(void));
typedef void (*fn_NStatManagerQueryAllSourcesUpdate)(NStatManagerRef manager, void (^completion)(void));
typedef void (*fn_NStatSourceSetDescriptionBlock)(NStatSourceRef src, void (^desc_block)(CFDictionaryRef desc));
typedef void (*fn_NStatSourceSetCountsBlock)(NStatSourceRef src, void (^counts_block)(CFDictionaryRef counts));
typedef void (*fn_NStatSourceSetRemovedBlock)(NStatSourceRef src, void (^removed_block)(void));
typedef void (*fn_NStatSourceQueryDescription)(NStatSourceRef src);

typedef void (*nn_ntstat_desc_cb)(
    void *ctx,
    uint64_t flow_id,
    int32_t pid,
    int32_t epid,
    uint8_t proto,
    uint16_t local_port,
    uint8_t is_inactive,
    const char *proc_name
);
typedef void (*nn_ntstat_counts_cb)(
    void *ctx,
    uint64_t flow_id,
    uint64_t rx_bytes,
    uint64_t tx_bytes
);
typedef void (*nn_ntstat_removed_cb)(void *ctx, uint64_t flow_id);
typedef void (*nn_ntstat_ready_cb)(void *ctx);
typedef void (*nn_ntstat_free_ctx_cb)(void *ctx);

struct nn_ntstat_syms {
    int loaded;
    int available;
    fn_NStatManagerCreate ManagerCreate;
    fn_NStatManagerDestroy ManagerDestroy;
    fn_NStatManagerAddAllTCP ManagerAddAllTCP;
    fn_NStatManagerAddAllUDP ManagerAddAllUDP;
    fn_NStatManagerQueryAllSources ManagerQueryAllSources;
    fn_NStatManagerQueryAllSourcesDescriptions ManagerQueryAllSourcesDescriptions;
    fn_NStatManagerQueryAllSourcesUpdate ManagerQueryAllSourcesUpdate;
    fn_NStatSourceSetDescriptionBlock SourceSetDescriptionBlock;
    fn_NStatSourceSetCountsBlock SourceSetCountsBlock;
    fn_NStatSourceSetRemovedBlock SourceSetRemovedBlock;
    fn_NStatSourceQueryDescription SourceQueryDescription;

    CFStringRef kKeyPID;
    CFStringRef kKeyEPID;
    CFStringRef kKeyProcessName;
    CFStringRef kKeyLocal;
    CFStringRef kKeyProvider;
    CFStringRef kProviderTCP;
    CFStringRef kProviderUDP;
    CFStringRef kKeyTCPState;
    CFStringRef kTCPStateListen;
    CFStringRef kTCPStateClosed;
    CFStringRef kKeyRxBytes;
    CFStringRef kKeyTxBytes;
};

static struct nn_ntstat_syms g_nt = {0};
static pthread_mutex_t g_nt_init_lock = PTHREAD_MUTEX_INITIALIZER;
static _Atomic uint64_t g_next_flow_id = 1;

static CFStringRef load_cfstr_sym(void *lib, const char *name) {
    const CFStringRef *ptr = (const CFStringRef *)dlsym(lib, name);
    if (!ptr || !*ptr) {
        return NULL;
    }
    return *ptr;
}

static int ensure_ntstat_loaded(void) {
    pthread_mutex_lock(&g_nt_init_lock);
    if (g_nt.loaded) {
        int avail = g_nt.available;
        pthread_mutex_unlock(&g_nt_init_lock);
        return avail;
    }
    g_nt.loaded = 1;

    void *lib = dlopen(
        "/System/Library/PrivateFrameworks/NetworkStatistics.framework/NetworkStatistics",
        RTLD_LAZY | RTLD_LOCAL
    );
    if (!lib) {
        const char *err = dlerror();
        fprintf(
            stderr,
            "nnshaperd ntstat: dlopen NetworkStatistics.framework failed: %s\n",
            err ? err : "unknown error"
        );
        pthread_mutex_unlock(&g_nt_init_lock);
        return 0;
    }

    g_nt.ManagerCreate = (fn_NStatManagerCreate)dlsym(lib, "NStatManagerCreate");
    g_nt.ManagerDestroy = (fn_NStatManagerDestroy)dlsym(lib, "NStatManagerDestroy");
    g_nt.ManagerAddAllTCP = (fn_NStatManagerAddAllTCP)dlsym(lib, "NStatManagerAddAllTCP");
    g_nt.ManagerAddAllUDP = (fn_NStatManagerAddAllUDP)dlsym(lib, "NStatManagerAddAllUDP");
    g_nt.ManagerQueryAllSources = (fn_NStatManagerQueryAllSources)dlsym(lib, "NStatManagerQueryAllSources");
    g_nt.ManagerQueryAllSourcesDescriptions =
        (fn_NStatManagerQueryAllSourcesDescriptions)dlsym(lib, "NStatManagerQueryAllSourcesDescriptions");
    g_nt.ManagerQueryAllSourcesUpdate =
        (fn_NStatManagerQueryAllSourcesUpdate)dlsym(lib, "NStatManagerQueryAllSourcesUpdate");
    g_nt.SourceSetDescriptionBlock =
        (fn_NStatSourceSetDescriptionBlock)dlsym(lib, "NStatSourceSetDescriptionBlock");
    g_nt.SourceSetCountsBlock = (fn_NStatSourceSetCountsBlock)dlsym(lib, "NStatSourceSetCountsBlock");
    g_nt.SourceSetRemovedBlock = (fn_NStatSourceSetRemovedBlock)dlsym(lib, "NStatSourceSetRemovedBlock");
    g_nt.SourceQueryDescription = (fn_NStatSourceQueryDescription)dlsym(lib, "NStatSourceQueryDescription");

    g_nt.kKeyPID = load_cfstr_sym(lib, "kNStatSrcKeyPID");
    g_nt.kKeyEPID = load_cfstr_sym(lib, "kNStatSrcKeyEPID");
    g_nt.kKeyProcessName = load_cfstr_sym(lib, "kNStatSrcKeyProcessName");
    g_nt.kKeyLocal = load_cfstr_sym(lib, "kNStatSrcKeyLocal");
    g_nt.kKeyProvider = load_cfstr_sym(lib, "kNStatSrcKeyProvider");
    g_nt.kProviderTCP = load_cfstr_sym(lib, "kNStatProviderTCP");
    g_nt.kProviderUDP = load_cfstr_sym(lib, "kNStatProviderUDP");
    g_nt.kKeyTCPState = load_cfstr_sym(lib, "kNStatSrcKeyTCPState");
    g_nt.kTCPStateListen = load_cfstr_sym(lib, "kNStatSrcTCPStateListen");
    g_nt.kTCPStateClosed = load_cfstr_sym(lib, "kNStatSrcTCPStateClosed");
    g_nt.kKeyRxBytes = load_cfstr_sym(lib, "kNStatSrcKeyRxBytes");
    g_nt.kKeyTxBytes = load_cfstr_sym(lib, "kNStatSrcKeyTxBytes");

    if (g_nt.ManagerCreate &&
        g_nt.ManagerDestroy &&
        g_nt.ManagerAddAllTCP &&
        g_nt.ManagerAddAllUDP &&
        g_nt.ManagerQueryAllSourcesUpdate &&
        g_nt.SourceSetDescriptionBlock &&
        g_nt.SourceSetCountsBlock &&
        g_nt.SourceSetRemovedBlock &&
        g_nt.kKeyPID &&
        g_nt.kKeyLocal &&
        g_nt.kKeyProvider &&
        g_nt.kKeyRxBytes &&
        g_nt.kKeyTxBytes) {
        g_nt.available = 1;
    } else {
        fprintf(
            stderr,
            "nnshaperd ntstat: required symbols missing in NetworkStatistics.framework\n"
        );
    }

    int avail = g_nt.available;
    pthread_mutex_unlock(&g_nt_init_lock);
    return avail;
}

static int dict_get_i64(CFDictionaryRef dict, CFStringRef key, int64_t *out_val) {
    if (!dict || !key || !out_val) {
        return 0;
    }
    CFTypeRef val = CFDictionaryGetValue(dict, key);
    if (!val || CFGetTypeID(val) != CFNumberGetTypeID()) {
        return 0;
    }
    int64_t tmp = 0;
    if (!CFNumberGetValue((CFNumberRef)val, kCFNumberSInt64Type, &tmp)) {
        return 0;
    }
    *out_val = tmp;
    return 1;
}

static uint8_t parse_ntstat_proto(CFDictionaryRef dict) {
    if (!dict || !g_nt.kKeyProvider) {
        return 0;
    }
    CFTypeRef val = CFDictionaryGetValue(dict, g_nt.kKeyProvider);
    if (!val) {
        return 0;
    }
    CFTypeID tid = CFGetTypeID(val);
    if (tid == CFStringGetTypeID()) {
        CFStringRef s = (CFStringRef)val;
        if ((g_nt.kProviderTCP && CFEqual(s, g_nt.kProviderTCP)) ||
            CFStringCompare(s, CFSTR("TCP"), kCFCompareCaseInsensitive) == kCFCompareEqualTo) {
            return 6;
        }
        if ((g_nt.kProviderUDP && CFEqual(s, g_nt.kProviderUDP)) ||
            CFStringCompare(s, CFSTR("UDP"), kCFCompareCaseInsensitive) == kCFCompareEqualTo) {
            return 17;
        }
    } else if (tid == CFNumberGetTypeID()) {
        int64_t num = 0;
        if (CFNumberGetValue((CFNumberRef)val, kCFNumberSInt64Type, &num)) {
            /* NSTAT_PROVIDER_TCP = 2, NSTAT_PROVIDER_UDP = 3 */
            if (num == 2 || num == IPPROTO_TCP) {
                return 6;
            }
            if (num == 3 || num == IPPROTO_UDP) {
                return 17;
            }
        }
    }
    return 0;
}

static uint16_t parse_ntstat_local_port(CFDictionaryRef dict) {
    if (!dict || !g_nt.kKeyLocal) {
        return 0;
    }
    CFTypeRef val = CFDictionaryGetValue(dict, g_nt.kKeyLocal);
    if (!val || CFGetTypeID(val) != CFDataGetTypeID()) {
        return 0;
    }
    CFDataRef data = (CFDataRef)val;
    CFIndex len = CFDataGetLength(data);
    const uint8_t *ptr = CFDataGetBytePtr(data);
    if (!ptr || len < (CFIndex)sizeof(struct sockaddr)) {
        return 0;
    }
    const struct sockaddr *sa = (const struct sockaddr *)ptr;
    if (sa->sa_family == AF_INET && len >= (CFIndex)sizeof(struct sockaddr_in)) {
        return ntohs(((const struct sockaddr_in *)ptr)->sin_port);
    }
    if (sa->sa_family == AF_INET6 && len >= (CFIndex)sizeof(struct sockaddr_in6)) {
        return ntohs(((const struct sockaddr_in6 *)ptr)->sin6_port);
    }
    return 0;
}

static uint8_t parse_ntstat_tcp_inactive(CFDictionaryRef dict) {
    if (!dict || !g_nt.kKeyTCPState) {
        return 0;
    }
    CFTypeRef val = CFDictionaryGetValue(dict, g_nt.kKeyTCPState);
    if (!val) {
        return 0;
    }
    CFTypeID tid = CFGetTypeID(val);
    if (tid == CFStringGetTypeID()) {
        CFStringRef s = (CFStringRef)val;
        if ((g_nt.kTCPStateListen && CFEqual(s, g_nt.kTCPStateListen)) ||
            (g_nt.kTCPStateClosed && CFEqual(s, g_nt.kTCPStateClosed)) ||
            CFStringCompare(s, CFSTR("Listen"), kCFCompareCaseInsensitive) == kCFCompareEqualTo ||
            CFStringCompare(s, CFSTR("Closed"), kCFCompareCaseInsensitive) == kCFCompareEqualTo) {
            return 1;
        }
    } else if (tid == CFNumberGetTypeID()) {
        int64_t st = -1;
        if (CFNumberGetValue((CFNumberRef)val, kCFNumberSInt64Type, &st)) {
            if (st == TSI_S_LISTEN || st == TSI_S_CLOSED) {
                return 1;
            }
        }
    }
    return 0;
}

typedef struct nn_ntstat_stream {
    NStatManagerRef manager;
    dispatch_queue_t queue;
    void *ctx;
    nn_ntstat_desc_cb on_desc;
    nn_ntstat_counts_cb on_counts;
    nn_ntstat_removed_cb on_removed;
    nn_ntstat_ready_cb on_ready;
    nn_ntstat_free_ctx_cb on_free_ctx;
    _Atomic int stopped;
} nn_ntstat_stream;

static void nn_ntstat_queue_finalizer(void *context) {
    nn_ntstat_stream *stream = (nn_ntstat_stream *)context;
    if (!stream) {
        return;
    }
    if (stream->on_free_ctx && stream->ctx) {
        stream->on_free_ctx(stream->ctx);
        stream->ctx = NULL;
    }
    free(stream);
}

void *nn_ntstat_start(
    void *ctx,
    nn_ntstat_desc_cb on_desc,
    nn_ntstat_counts_cb on_counts,
    nn_ntstat_removed_cb on_removed,
    nn_ntstat_ready_cb on_ready,
    nn_ntstat_free_ctx_cb on_free_ctx
) {
    if (!on_desc || !on_counts || !on_removed || !ensure_ntstat_loaded()) {
        return NULL;
    }

    nn_ntstat_stream *stream = (nn_ntstat_stream *)calloc(1, sizeof(nn_ntstat_stream));
    if (!stream) {
        return NULL;
    }

    dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
        DISPATCH_QUEUE_SERIAL,
        QOS_CLASS_USER_INTERACTIVE,
        0
    );
    stream->queue = dispatch_queue_create("dev.nachr.nnshaperd.ntstat", attr);
    if (!stream->queue) {
        free(stream);
        return NULL;
    }

    stream->ctx = ctx;
    stream->on_desc = on_desc;
    stream->on_counts = on_counts;
    stream->on_removed = on_removed;
    stream->on_ready = on_ready;
    stream->on_free_ctx = on_free_ctx;
    atomic_store(&stream->stopped, 0);

    __block int ok = 0;
    dispatch_sync(stream->queue, ^{
        stream->manager = g_nt.ManagerCreate(
            kCFAllocatorDefault,
            stream->queue,
            ^(NStatSourceRef src) {
                if (!src || atomic_load(&stream->stopped)) {
                    return;
                }
                uint64_t flow_id = atomic_fetch_add(&g_next_flow_id, 1);
                __block uint8_t is_removed = 0;
                __block uint8_t has_port = 0;
                __block uint8_t cached_proto = 0;

                g_nt.SourceSetDescriptionBlock(src, ^(CFDictionaryRef desc) {
                    if (is_removed || atomic_load(&stream->stopped) || !desc) {
                        return;
                    }

                    int64_t pid64 = 0;
                    int64_t epid64 = 0;
                    (void)dict_get_i64(desc, g_nt.kKeyPID, &pid64);
                    if (g_nt.kKeyEPID) {
                        (void)dict_get_i64(desc, g_nt.kKeyEPID, &epid64);
                    }

                    uint8_t proto = parse_ntstat_proto(desc);
                    if (proto != 0) {
                        cached_proto = proto;
                    } else {
                        proto = cached_proto;
                    }

                    uint16_t lport = parse_ntstat_local_port(desc);
                    if (lport > 0) {
                        has_port = 1;
                    }

                    uint8_t inactive = (proto == 6) ? parse_ntstat_tcp_inactive(desc) : 0;

                    char proc_name[128];
                    proc_name[0] = '\0';
                    if (g_nt.kKeyProcessName) {
                        CFTypeRef pval = CFDictionaryGetValue(desc, g_nt.kKeyProcessName);
                        if (pval && CFGetTypeID(pval) == CFStringGetTypeID()) {
                            (void)CFStringGetCString(
                                (CFStringRef)pval,
                                proc_name,
                                (CFIndex)sizeof(proc_name),
                                kCFStringEncodingUTF8
                            );
                        }
                    }

                    stream->on_desc(
                        stream->ctx,
                        flow_id,
                        (int32_t)pid64,
                        (int32_t)epid64,
                        proto,
                        lport,
                        inactive,
                        proc_name
                    );

                    int64_t rx64 = 0;
                    int64_t tx64 = 0;
                    int has_rx = dict_get_i64(desc, g_nt.kKeyRxBytes, &rx64);
                    int has_tx = dict_get_i64(desc, g_nt.kKeyTxBytes, &tx64);
                    if (has_rx || has_tx) {
                        uint64_t rx = (rx64 > 0) ? (uint64_t)rx64 : 0;
                        uint64_t tx = (tx64 > 0) ? (uint64_t)tx64 : 0;
                        stream->on_counts(stream->ctx, flow_id, rx, tx);
                    }
                });

                g_nt.SourceSetCountsBlock(src, ^(CFDictionaryRef counts) {
                    if (is_removed || atomic_load(&stream->stopped) || !counts) {
                        return;
                    }
                    if (!has_port && g_nt.SourceQueryDescription) {
                        g_nt.SourceQueryDescription(src);
                    }
                    int64_t rx64 = 0;
                    int64_t tx64 = 0;
                    int has_rx = dict_get_i64(counts, g_nt.kKeyRxBytes, &rx64);
                    int has_tx = dict_get_i64(counts, g_nt.kKeyTxBytes, &tx64);
                    if (has_rx || has_tx) {
                        uint64_t rx = (rx64 > 0) ? (uint64_t)rx64 : 0;
                        uint64_t tx = (tx64 > 0) ? (uint64_t)tx64 : 0;
                        stream->on_counts(stream->ctx, flow_id, rx, tx);
                    }
                });

                g_nt.SourceSetRemovedBlock(src, ^{
                    if (is_removed) {
                        return;
                    }
                    is_removed = 1;
                    if (!atomic_load(&stream->stopped)) {
                        stream->on_removed(stream->ctx, flow_id);
                    }
                });

                if (g_nt.SourceQueryDescription) {
                    g_nt.SourceQueryDescription(src);
                }
            }
        );

        if (!stream->manager) {
            fprintf(stderr, "nnshaperd ntstat: NStatManagerCreate returned NULL\n");
            return;
        }

        /* NStatManagerAddAllTCP/UDP return BOOL (1 = YES on success, 0 = NO on failure) */
        int rc_tcp = g_nt.ManagerAddAllTCP(stream->manager);
        int rc_udp = g_nt.ManagerAddAllUDP(stream->manager);
        if (!rc_tcp) {
            fprintf(stderr, "nnshaperd ntstat: NStatManagerAddAllTCP failed (rc=0)\n");
        }
        if (!rc_udp) {
            fprintf(stderr, "nnshaperd ntstat: NStatManagerAddAllUDP failed (rc=0)\n");
        }
        if (!rc_tcp && !rc_udp) {
            g_nt.ManagerDestroy(stream->manager);
            stream->manager = NULL;
            return;
        }

        /* Arm queue finalizer only on success so `stream` and `ctx` outlive all async GCD
         * source cancellation and block teardown on `stream->queue`. */
        dispatch_set_context(stream->queue, stream);
        dispatch_set_finalizer_f(stream->queue, nn_ntstat_queue_finalizer);
        ok = 1;

        if (g_nt.ManagerQueryAllSourcesDescriptions) {
            g_nt.ManagerQueryAllSourcesDescriptions(stream->manager, ^{
                if (atomic_load(&stream->stopped) || !stream->manager) {
                    return;
                }
                g_nt.ManagerQueryAllSourcesUpdate(stream->manager, ^{
                    if (!atomic_load(&stream->stopped) && stream->on_ready) {
                        stream->on_ready(stream->ctx);
                    }
                });
            });
        } else if (g_nt.ManagerQueryAllSources) {
            g_nt.ManagerQueryAllSources(stream->manager, ^{
                if (!atomic_load(&stream->stopped) && stream->on_ready) {
                    stream->on_ready(stream->ctx);
                }
            });
        } else if (stream->on_ready) {
            stream->on_ready(stream->ctx);
        }
    });

    if (!ok) {
        dispatch_release(stream->queue);
        free(stream);
        return NULL;
    }

    return (void *)stream;
}

void nn_ntstat_request_update(void *raw_stream) {
    if (!raw_stream) {
        return;
    }
    nn_ntstat_stream *stream = (nn_ntstat_stream *)raw_stream;
    if (atomic_load(&stream->stopped)) {
        return;
    }
    dispatch_queue_t q = stream->queue;
    if (!q) {
        return;
    }
    dispatch_async(q, ^{
        if (atomic_load(&stream->stopped) || !stream->manager) {
            return;
        }
        g_nt.ManagerQueryAllSourcesUpdate(stream->manager, ^{});
    });
}

void nn_ntstat_request_descriptions(void *raw_stream) {
    if (!raw_stream) {
        return;
    }
    nn_ntstat_stream *stream = (nn_ntstat_stream *)raw_stream;
    if (atomic_load(&stream->stopped)) {
        return;
    }
    dispatch_queue_t q = stream->queue;
    if (!q) {
        return;
    }
    dispatch_async(q, ^{
        if (atomic_load(&stream->stopped) || !stream->manager) {
            return;
        }
        if (g_nt.ManagerQueryAllSourcesDescriptions) {
            g_nt.ManagerQueryAllSourcesDescriptions(stream->manager, ^{});
        }
    });
}

void nn_ntstat_stop(void *raw_stream) {
    if (!raw_stream) {
        return;
    }
    nn_ntstat_stream *stream = (nn_ntstat_stream *)raw_stream;
    if (atomic_exchange(&stream->stopped, 1) != 0) {
        return;
    }
    dispatch_queue_t q = stream->queue;
    if (!q) {
        return;
    }
    dispatch_sync(q, ^{
        if (stream->manager) {
            g_nt.ManagerDestroy(stream->manager);
            stream->manager = NULL;
        }
    });
    /* Drain queued blocks once synchronously; if internal dispatch_sources still hold
     * async cancel handlers on `q`, GCD keeps `q` retained and invokes
     * `nn_ntstat_queue_finalizer` to free `ctx` and `stream` only after full drain. */
    dispatch_sync(q, ^{});
    stream->queue = NULL;
    dispatch_release(q);
}
