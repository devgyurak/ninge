// SPDX-License-Identifier: Apache-2.0
// Wireless ROM: a program that uses the internet the way homebrew does, through DSWiFi. It connects to the
// access point the firmware names, gets its address by DHCP, looks a name up, exchanges a datagram
// and then a few bytes over TCP, and prints one line for each step on engine A's text console. The
// expected text is in crates/runner/tests/wifi.rs. Our own source; DSWiFi and the rest of the SDK come
// from the BlocksDS image at build time and are never copied into this repository.
#include <arpa/inet.h>
#include <dswifi9.h>
#include <nds.h>
#include <netdb.h>
#include <netinet/in.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>

// The port both services are on: 7, echo.
#define PORT 7

static struct sockaddr_in server;

// Connects to the first access point of the firmware's settings that is on the air.
static bool join(void)
{
    Wifi_AutoConnect();
    while (1)
    {
        int status = Wifi_AssocStatus();
        if (status == ASSOCSTATUS_ASSOCIATED)
            return true;
        if (status == ASSOCSTATUS_CANNOTCONNECT)
            return false;
        cothread_yield_irq(IRQ_VBLANK);
    }
}

static const char *exchange(int type)
{
    static char answer[16];
    memset(answer, 0, sizeof(answer));

    int s = socket(AF_INET, type, 0);
    if (s < 0)
        return "no socket";
    if (connect(s, (struct sockaddr *)&server, sizeof(server)) != 0)
    {
        closesocket(s);
        return "refused";
    }
    send(s, "ping", 4, 0);
    int length = recv(s, answer, sizeof(answer) - 1, 0);
    closesocket(s);
    return length > 0 ? answer : "nothing";
}

int main(void)
{
    videoSetMode(MODE_0_2D);
    vramSetBankA(VRAM_A_MAIN_BG);
    consoleInit(NULL, 0, BgType_Text4bpp, BgSize_T_256x256, 31, 0, true, true);

    printf("init: %s\n", Wifi_InitDefault(INIT_ONLY | WIFI_DS_MODE_ONLY) ? "ok" : "failed");
    printf("join: %s\n", join() ? "ok" : "failed");

    struct in_addr address = { .s_addr = Wifi_GetIP() };
    printf("address: %s\n", inet_ntoa(address));

    struct addrinfo hints = { .ai_family = AF_INET };
    struct addrinfo *found = NULL;
    bool known = getaddrinfo("echo.test", NULL, &hints, &found) == 0;
    if (known)
        server.sin_addr = ((struct sockaddr_in *)found->ai_addr)->sin_addr;
    server.sin_family = AF_INET;
    server.sin_port = htons(PORT);
    printf("name: %s\n", known ? inet_ntoa(server.sin_addr) : "unknown");

    printf("udp: %s\n", exchange(SOCK_DGRAM));
    printf("tcp: %s\n", exchange(SOCK_STREAM));
    printf("done\n");

    while (1)
        cothread_yield_irq(IRQ_VBLANK);
}
