// A small Go web service instrumented with OpenTelemetry only: otelhttp for the server and the
// outgoing client, the slog bridge for logs, OTLP/HTTP exporters configured by the standard
// OTEL_* variables. Nothing in it knows about Glint; examples/otel/check.py points the exporters
// at a sandbox glintd and checks what arrives.
//
//	GET /orders/{id}  200: a child span and a database span
//	GET /boom         500: an error recorded with its stack trace
//	GET /upstream     502: an outgoing call that answered 503
//	GET /logged       200: an error the handler caught and logged
//	GET /down         503: the upstream the /upstream handler calls
package main

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"time"

	"go.opentelemetry.io/contrib/bridges/otelslog"
	"go.opentelemetry.io/contrib/instrumentation/net/http/otelhttp"
	"go.opentelemetry.io/otel"
	"go.opentelemetry.io/otel/attribute"
	"go.opentelemetry.io/otel/codes"
	"go.opentelemetry.io/otel/exporters/otlp/otlplog/otlploghttp"
	"go.opentelemetry.io/otel/exporters/otlp/otlptrace/otlptracehttp"
	"go.opentelemetry.io/otel/log/global"
	sdklog "go.opentelemetry.io/otel/sdk/log"
	"go.opentelemetry.io/otel/sdk/resource"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/trace"
)

// route tags the request span with the pattern the mux matched (`GET /orders/{id}`), which
// otelhttp cannot know when the span starts. This is the usual setup for a net/http service.
func route(h http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		span := trace.SpanFromContext(r.Context())
		span.SetName(r.Pattern)
		if _, path, ok := strings.Cut(r.Pattern, " "); ok {
			span.SetAttributes(attribute.String("http.route", path))
		}
		h(w, r)
	}
}

var (
	tracer = otel.Tracer("example/orders")
	logger = otelslog.NewLogger("example/orders")
	client = http.Client{Transport: otelhttp.NewTransport(http.DefaultTransport)}
	addr   string
)

func loadOrder(ctx context.Context, id string) error {
	ctx, span := tracer.Start(ctx, "loadOrder")
	defer span.End()
	// What a database driver's instrumentation (otelsql, pgx's tracer) records for a query.
	_, db := tracer.Start(ctx, "SELECT shop.orders", trace.WithSpanKind(trace.SpanKindClient), trace.WithAttributes(
		attribute.String("db.system.name", "postgresql"),
		attribute.String("db.namespace", "shop"),
		attribute.String("db.query.text", "SELECT id, total FROM orders WHERE id = $1"),
	))
	time.Sleep(3 * time.Millisecond)
	db.End()
	if id == "0" {
		return errors.New("order 0 does not exist")
	}
	return nil
}

func chargeCard(ctx context.Context, cents int) error {
	_, span := tracer.Start(ctx, "chargeCard")
	defer span.End()
	if cents <= 0 {
		err := fmt.Errorf("amount must be positive, got %d", cents)
		span.RecordError(err, trace.WithStackTrace(true))
		span.SetStatus(codes.Error, err.Error())
		return err
	}
	return nil
}

func main() {
	ctx := context.Background()
	res, _ := resource.New(ctx, resource.WithFromEnv(), resource.WithTelemetrySDK(), resource.WithProcess(), resource.WithHost())
	te, err := otlptracehttp.New(ctx)
	if err != nil {
		panic(err)
	}
	tp := sdktrace.NewTracerProvider(sdktrace.WithBatcher(te, sdktrace.WithBatchTimeout(200*time.Millisecond)), sdktrace.WithResource(res))
	otel.SetTracerProvider(tp)
	le, err := otlploghttp.New(ctx)
	if err != nil {
		panic(err)
	}
	lp := sdklog.NewLoggerProvider(sdklog.WithProcessor(sdklog.NewBatchProcessor(le, sdklog.WithExportInterval(200*time.Millisecond))), sdklog.WithResource(res))
	global.SetLoggerProvider(lp)

	mux := http.NewServeMux()
	mux.HandleFunc("GET /orders/{id}", route(func(w http.ResponseWriter, r *http.Request) {
		if err := loadOrder(r.Context(), r.PathValue("id")); err != nil {
			http.Error(w, err.Error(), http.StatusNotFound)
			return
		}
		logger.InfoContext(r.Context(), "order loaded", "id", r.PathValue("id"))
		fmt.Fprintln(w, `{"id":`+r.PathValue("id")+`}`)
	}))
	mux.HandleFunc("GET /boom", route(func(w http.ResponseWriter, r *http.Request) {
		if err := chargeCard(r.Context(), -5); err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
	}))
	mux.HandleFunc("GET /down", route(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "maintenance", http.StatusServiceUnavailable)
	}))
	mux.HandleFunc("GET /upstream", route(func(w http.ResponseWriter, r *http.Request) {
		req, _ := http.NewRequestWithContext(r.Context(), "GET", "http://"+addr+"/down", nil)
		resp, err := client.Do(req)
		if err == nil {
			resp.Body.Close()
		}
		http.Error(w, "upstream failed", http.StatusBadGateway)
	}))
	mux.HandleFunc("GET /logged", route(func(w http.ResponseWriter, r *http.Request) {
		logger.ErrorContext(r.Context(), "could not refresh exchange rates", "error", "rates.example: connection reset")
		fmt.Fprintln(w, "ok")
	}))
	handler := otelhttp.NewHandler(mux, "http")

	ln, err := net.Listen("tcp", "127.0.0.1:"+os.Getenv("PORT"))
	if err != nil {
		panic(err)
	}
	addr = ln.Addr().String()
	srv := &http.Server{Handler: handler}
	go srv.Serve(ln)
	fmt.Println("listening on", addr)

	stop := make(chan os.Signal, 1)
	signal.Notify(stop, syscall.SIGINT, syscall.SIGTERM)
	<-stop
	sctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	_ = srv.Shutdown(sctx)
	_ = tp.Shutdown(sctx)
	_ = lp.Shutdown(sctx)
}
