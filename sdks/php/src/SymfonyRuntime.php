<?php

declare(strict_types=1);

namespace Glint;

/**
 * Symfony's default runtime, with one change: the kernel (or the console application) is handed
 * to Glint before it runs. Named in APP_RUNTIME by Symfony::preload(), only for apps that use the
 * default runtime; loaded by vendor/autoload_runtime.php, after Composer's autoloader.
 */
class SymfonyRuntime extends \Symfony\Component\Runtime\SymfonyRuntime
{
    public function getRunner(?object $application): \Symfony\Component\Runtime\RunnerInterface
    {
        try {
            Symfony::attach($application);
        } catch (\Throwable) {
            // never break the app
        }
        return parent::getRunner($application);
    }
}
