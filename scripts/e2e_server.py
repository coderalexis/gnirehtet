#!/usr/bin/env python3
"""Local endpoints for the end-to-end tests of gnirehtet.

- download port (TCP): sends SIZE random bytes to every client, then waits
  until the client closes the connection;
- upload port (TCP): receives everything a client sends;
- echo port (UDP): sends every line back, prefixed by the number of lines
  received so far from this client (to know in which direction data are lost);
- DNS port (UDP): answers 10.0.2.2 to every DNS query.

They listen on 127.0.0.1 and, if IPv6 is available on this computer, on ::1.

One line is appended to the log file for every finished connection:

    download ok <MB/s> <start> <end> <IP version>
    upload ok <size> <md5> <MB/s> <start> <end> <IP version>
    download|upload error <message>

The first line is "ready <md5 of the downloaded data> <IP versions>".
"""
import argparse
import hashlib
import os
import socket
import threading
import time

LISTEN_ADDRESSES = {4: (socket.AF_INET, "127.0.0.1"), 6: (socket.AF_INET6, "::1")}


def bind(version, kind, port):
    family, address = LISTEN_ADDRESSES[version]
    server = socket.socket(family, kind)
    try:
        if os.name != "nt":
            # on Windows, this option allows several servers to use the same port
            server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        if version == 6:
            server.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        server.bind((address, port))
    except OSError:
        server.close()
        raise
    return server


def dns_answer(query):
    """Build the answer to a DNS query containing one question of type A."""
    end = query.index(b"\0", 12) + 5  # end of the name, type and class
    header = query[:2] + b"\x81\x80" + b"\0\1\0\1\0\0\0\0"
    answer = b"\xc0\x0c" + b"\0\1\0\1" + b"\0\0\0\0" + b"\0\4" + bytes([10, 0, 2, 2])
    return header + query[12:end] + answer


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--download-port", type=int, required=True)
    parser.add_argument("--upload-port", type=int, required=True)
    parser.add_argument("--echo-port", type=int, required=True)
    parser.add_argument("--dns-port", type=int, required=True)
    parser.add_argument("--size-mb", type=int, required=True)
    parser.add_argument("--log", required=True)
    args = parser.parse_args()

    blob = os.urandom(1 << 20) * args.size_mb
    lock = threading.Lock()

    def log(line):
        with lock:
            with open(args.log, "a", newline="\n") as f:
                f.write(line + "\n")

    def timing(size, start, version):
        end = time.time()
        return "%.2f %.3f %.3f %d" % (size / max(end - start, 1e-6) / 1e6, start, end, version)

    def download(conn, version):
        start = time.time()
        try:
            conn.sendall(blob)
            conn.shutdown(socket.SHUT_WR)
            while conn.recv(65536):
                pass
        except OSError as e:
            log("download error %s" % e)
            return
        finally:
            conn.close()
        log("download ok " + timing(len(blob), start, version))

    def upload(conn, version):
        start = time.time()
        md5 = hashlib.md5()
        size = 0
        try:
            while True:
                data = conn.recv(1 << 20)
                if not data:
                    break
                size += len(data)
                md5.update(data)
        except OSError as e:
            log("upload error %s" % e)
            return
        finally:
            conn.close()
        log("upload ok %d %s %s" % (size, md5.hexdigest(), timing(size, start, version)))

    def serve_tcp(server, version, handler):
        while True:
            conn, _ = server.accept()
            threading.Thread(target=handler, args=(conn, version), daemon=True).start()

    def serve_udp(server, handler):
        while True:
            try:
                data, client = server.recvfrom(65536)
                server.sendto(handler(data, client), client)
            except (OSError, ValueError, IndexError):
                # on Windows, recvfrom() fails if a previous client closed its socket
                pass

    received = {}

    def echo(data, client):
        reply = b""
        # several lines may have been merged by the client
        for line in data.splitlines(True):
            received[client] = received.get(client, 0) + 1
            reply += b"%d %s" % (received[client], line)
        return reply

    def serve(version):
        endpoints = [
            (serve_tcp, bind(version, socket.SOCK_STREAM, args.download_port), version, download),
            (serve_tcp, bind(version, socket.SOCK_STREAM, args.upload_port), version, upload),
            (serve_udp, bind(version, socket.SOCK_DGRAM, args.echo_port), echo),
            (serve_udp, bind(version, socket.SOCK_DGRAM, args.dns_port), lambda data, _: dns_answer(data)),
        ]
        for target, server, *handler_args in endpoints:
            if server.type == socket.SOCK_STREAM:
                server.listen(32)
            threading.Thread(target=target, args=(server, *handler_args), daemon=True).start()

    serve(4)
    versions = "4"
    try:
        serve(6)
        versions += ",6"
    except OSError as e:
        print("IPv6 is not available on this computer: %s" % e)

    log("ready %s %s" % (hashlib.md5(blob).hexdigest(), versions))
    threading.Event().wait()


if __name__ == "__main__":
    main()
