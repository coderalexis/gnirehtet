#!/usr/bin/env python3
"""Local endpoints for the end-to-end tests of gnirehtet.

- download port: sends SIZE random bytes to every client, then waits until the
  client closes the connection;
- upload port: receives everything a client sends.

One line is appended to the log file for every finished connection.
"""
import argparse
import hashlib
import os
import socket
import threading
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--download-port", type=int, required=True)
    parser.add_argument("--upload-port", type=int, required=True)
    parser.add_argument("--size-mb", type=int, required=True)
    parser.add_argument("--log", required=True)
    args = parser.parse_args()

    blob = os.urandom(1 << 20) * args.size_mb
    lock = threading.Lock()

    def log(line):
        with lock:
            with open(args.log, "a") as f:
                f.write(line + "\n")

    def download(conn):
        start = time.perf_counter()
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
        log("download ok %.2f" % (len(blob) / (time.perf_counter() - start) / 1e6))

    def upload(conn):
        start = time.perf_counter()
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
        log("upload ok %d %s %.2f" % (size, md5.hexdigest(), size / (time.perf_counter() - start) / 1e6))

    def serve(port, handler):
        server = socket.socket()
        server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        server.bind(("127.0.0.1", port))
        server.listen(32)
        while True:
            conn, _ = server.accept()
            threading.Thread(target=handler, args=(conn,), daemon=True).start()

    log("ready %s" % hashlib.md5(blob).hexdigest())
    threading.Thread(target=serve, args=(args.upload_port, upload), daemon=True).start()
    serve(args.download_port, download)


if __name__ == "__main__":
    main()
